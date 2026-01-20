// Package invoice provides functionality for generating invoice PDFs
// by calling the VoltaInvoice Rust CLI binary.
//
// # Architecture Decision: Why stdin/stdout over CGO?
//
// We chose subprocess communication via stdin/stdout over CGO for several reasons:
//
// 1. **Build Simplicity**: CGO requires gcc/clang at build time, making
//    cross-compilation painful. With subprocess, we just need the pre-built
//    Rust binary.
//
// 2. **Process Isolation**: If the Rust code panics, it only crashes the
//    subprocess—not the entire Go process. This is critical for a production
//    server where one bad invoice shouldn't bring down the whole API.
//
// 3. **Independent Versioning**: We can update the Rust binary without
//    recompiling the Go code. Just swap the binary and restart.
//
// 4. **Debuggability**: Easy to test the pipeline manually:
//    echo '{"invoice_number":"INV-001",...}' | ./volta-cli > test.pdf
//
// 5. **Memory Safety**: Each invocation runs in its own memory space.
//    No shared memory means no risk of memory corruption between calls.
//
// The ~5ms subprocess overhead per call is acceptable for our use case
// (server-side PDF generation for API users). For ultra-high-throughput
// scenarios, consider process pooling or FFI.
package invoice

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"sync"
	"time"
)

// ============================================================================
// ERROR TYPES
// ============================================================================

// VoltaError represents an error returned by the Rust CLI.
// The structure matches the Rust VoltaError enum serialization.
type VoltaError struct {
	Type    string `json:"type"`
	Message string `json:"message"`
}

func (e *VoltaError) Error() string {
	return fmt.Sprintf("%s: %s", e.Type, e.Message)
}

// GenerationError wraps errors from the PDF generation process.
type GenerationError struct {
	// Stage indicates where the error occurred
	Stage string

	// Underlying error
	Err error

	// VoltaError is set if the error came from the Rust CLI
	VoltaError *VoltaError

	// Stderr contains the raw stderr output (for debugging)
	Stderr string
}

func (e *GenerationError) Error() string {
	if e.VoltaError != nil {
		return fmt.Sprintf("invoice generation failed at %s: %s", e.Stage, e.VoltaError.Error())
	}
	if e.Err != nil {
		return fmt.Sprintf("invoice generation failed at %s: %v", e.Stage, e.Err)
	}
	return fmt.Sprintf("invoice generation failed at %s", e.Stage)
}

func (e *GenerationError) Unwrap() error {
	return e.Err
}

// ============================================================================
// DATA STRUCTURES
// ============================================================================

// LineItem represents a single line item on the invoice.
type LineItem struct {
	Description string  `json:"description"`
	Quantity    float64 `json:"quantity"`
	UnitPrice   float64 `json:"unit_price"`
}

// Total calculates the total for this line item.
func (item *LineItem) Total() float64 {
	return item.Quantity * item.UnitPrice
}

// InvoiceRequest contains the data needed to generate an invoice PDF.
// This structure must match the Rust InvoiceData struct exactly.
type InvoiceRequest struct {
	// Invoice metadata
	InvoiceNumber string `json:"invoice_number"`
	IssueDate     string `json:"issue_date"`
	DueDate       string `json:"due_date"`

	// Sender information
	FromName    string  `json:"from_name"`
	FromAddress string  `json:"from_address"`
	FromEmail   *string `json:"from_email,omitempty"`
	FromPhone   *string `json:"from_phone,omitempty"`

	// Recipient information
	ToName    string  `json:"to_name"`
	ToAddress string  `json:"to_address"`
	ToEmail   *string `json:"to_email,omitempty"`

	// Line items
	Items []LineItem `json:"items"`

	// Additional fields
	Notes    *string  `json:"notes,omitempty"`
	Currency string   `json:"currency,omitempty"`
	TaxRate  *float64 `json:"tax_rate,omitempty"`
	Discount *float64 `json:"discount,omitempty"`
}

// Validate performs basic validation on the invoice request.
func (r *InvoiceRequest) Validate() error {
	if r.InvoiceNumber == "" {
		return &GenerationError{Stage: "validation", Err: fmt.Errorf("invoice number is required")}
	}
	if r.FromName == "" {
		return &GenerationError{Stage: "validation", Err: fmt.Errorf("from name is required")}
	}
	if r.ToName == "" {
		return &GenerationError{Stage: "validation", Err: fmt.Errorf("to name is required")}
	}
	if len(r.Items) == 0 {
		return &GenerationError{Stage: "validation", Err: fmt.Errorf("at least one line item is required")}
	}
	for i, item := range r.Items {
		if item.Description == "" {
			return &GenerationError{Stage: "validation", Err: fmt.Errorf("line item %d has empty description", i+1)}
		}
		if item.Quantity <= 0 {
			return &GenerationError{Stage: "validation", Err: fmt.Errorf("line item %d has invalid quantity", i+1)}
		}
		if item.UnitPrice < 0 {
			return &GenerationError{Stage: "validation", Err: fmt.Errorf("line item %d has negative unit price", i+1)}
		}
	}
	return nil
}

// Subtotal calculates the sum of all line items.
func (r *InvoiceRequest) Subtotal() float64 {
	var total float64
	for _, item := range r.Items {
		total += item.Total()
	}
	return total
}

// DiscountAmount returns the discount amount.
func (r *InvoiceRequest) DiscountAmount() float64 {
	if r.Discount == nil {
		return 0
	}
	return *r.Discount
}

// TaxAmount calculates the tax amount.
func (r *InvoiceRequest) TaxAmount() float64 {
	if r.TaxRate == nil || *r.TaxRate <= 0 {
		return 0
	}
	taxable := r.Subtotal() - r.DiscountAmount()
	return taxable * (*r.TaxRate) / 100
}

// GrandTotal calculates the final total.
func (r *InvoiceRequest) GrandTotal() float64 {
	return r.Subtotal() - r.DiscountAmount() + r.TaxAmount()
}

// ============================================================================
// GENERATOR
// ============================================================================

// Generator handles PDF generation by calling the Rust CLI.
type Generator struct {
	// CLIPath is the path to the volta-cli binary
	CLIPath string

	// Timeout for PDF generation (default: 30s)
	Timeout time.Duration

	// mu protects concurrent access (not strictly necessary for exec, but good practice)
	mu sync.Mutex
}

// DefaultGenerator creates a new Generator with default settings.
// It looks for the volta-cli binary in the following locations:
// 1. ./volta-cli (current directory)
// 2. ./bin/volta-cli
// 3. VOLTA_CLI_PATH environment variable
func DefaultGenerator() (*Generator, error) {
	cliPath := os.Getenv("VOLTA_CLI_PATH")

	if cliPath == "" {
		// Try common locations
		candidates := []string{
			"./volta-cli",
			"./bin/volta-cli",
			"./volta-core/target/release/cli",
		}

		// Add .exe suffix on Windows
		for i, candidate := range candidates {
			if filepath.Ext(candidate) == "" {
				// Check both with and without .exe
				if _, err := os.Stat(candidate + ".exe"); err == nil {
					candidates[i] = candidate + ".exe"
				}
			}
		}

		for _, candidate := range candidates {
			if _, err := os.Stat(candidate); err == nil {
				cliPath = candidate
				break
			}
		}
	}

	if cliPath == "" {
		return nil, fmt.Errorf("volta-cli binary not found. Set VOLTA_CLI_PATH environment variable")
	}

	return &Generator{
		CLIPath: cliPath,
		Timeout: 30 * time.Second,
	}, nil
}

// NewGenerator creates a new Generator with the specified CLI path.
func NewGenerator(cliPath string) *Generator {
	return &Generator{
		CLIPath: cliPath,
		Timeout: 30 * time.Second,
	}
}

// GenerateInvoicePDF generates a PDF from the invoice data.
// It serializes the request to JSON, passes it to the Rust CLI via stdin,
// and returns the PDF bytes from stdout.
//
// Returns:
//   - []byte: The PDF file bytes on success
//   - error: A GenerationError with details on failure
func (g *Generator) GenerateInvoicePDF(ctx context.Context, data InvoiceRequest) ([]byte, error) {
	g.mu.Lock()
	defer g.mu.Unlock()

	// Validate input
	if err := data.Validate(); err != nil {
		return nil, err
	}

	// Set default currency if not provided
	if data.Currency == "" {
		data.Currency = "USD"
	}

	// Serialize to JSON
	jsonData, err := json.Marshal(data)
	if err != nil {
		return nil, &GenerationError{
			Stage: "serialization",
			Err:   fmt.Errorf("failed to serialize invoice data: %w", err),
		}
	}

	// Create context with timeout
	ctx, cancel := context.WithTimeout(ctx, g.Timeout)
	defer cancel()

	// Execute the CLI
	cmd := exec.CommandContext(ctx, g.CLIPath)

	// Set up pipes
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, &GenerationError{
			Stage: "subprocess",
			Err:   fmt.Errorf("failed to create stdin pipe: %w", err),
		}
	}

	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr

	// Start the process
	if err := cmd.Start(); err != nil {
		return nil, &GenerationError{
			Stage: "subprocess",
			Err:   fmt.Errorf("failed to start CLI: %w", err),
		}
	}

	// Write JSON to stdin
	go func() {
		defer stdin.Close()
		io.Copy(stdin, bytes.NewReader(jsonData))
	}()

	// Wait for completion
	if err := cmd.Wait(); err != nil {
		// Check if it was a timeout
		if ctx.Err() == context.DeadlineExceeded {
			return nil, &GenerationError{
				Stage: "subprocess",
				Err:   fmt.Errorf("PDF generation timed out after %s", g.Timeout),
			}
		}

		// Parse error from stderr
		stderrStr := stderr.String()
		var voltaErr VoltaError
		if jsonErr := json.Unmarshal(stderr.Bytes(), &voltaErr); jsonErr == nil {
			return nil, &GenerationError{
				Stage:      "generation",
				VoltaError: &voltaErr,
				Stderr:     stderrStr,
			}
		}

		// Unknown error
		return nil, &GenerationError{
			Stage:  "subprocess",
			Err:    fmt.Errorf("CLI exited with error: %w", err),
			Stderr: stderrStr,
		}
	}

	// Return PDF bytes
	pdfBytes := stdout.Bytes()
	if len(pdfBytes) == 0 {
		return nil, &GenerationError{
			Stage:  "output",
			Err:    fmt.Errorf("CLI produced empty output"),
			Stderr: stderr.String(),
		}
	}

	return pdfBytes, nil
}

// ============================================================================
// CONVENIENCE FUNCTION
// ============================================================================

// GenerateInvoicePDF is a convenience function that uses the default generator.
// For production use, consider creating a Generator instance for better control.
func GenerateInvoicePDF(data InvoiceRequest) ([]byte, error) {
	gen, err := DefaultGenerator()
	if err != nil {
		return nil, err
	}
	return gen.GenerateInvoicePDF(context.Background(), data)
}

// ============================================================================
// HELPER FUNCTIONS
// ============================================================================

// StringPtr is a helper to create a string pointer.
func StringPtr(s string) *string {
	return &s
}

// Float64Ptr is a helper to create a float64 pointer.
func Float64Ptr(f float64) *float64 {
	return &f
}
