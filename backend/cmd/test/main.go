// Package main provides a test command for the invoice generator.
// This can be used to verify the Go-to-Rust integration is working.
//
// Usage:
//
//	go run ./cmd/test/main.go
package main

import (
	"fmt"
	"log"
	"os"

	"github.com/voltainvoice/backend/invoice"
)

func main() {
	fmt.Println("VoltaInvoice Go-Rust Integration Test")
	fmt.Println("======================================")

	// Create sample invoice data
	data := invoice.InvoiceRequest{
		InvoiceNumber: "INV-2026-001",
		IssueDate:     "2026-01-17",
		DueDate:       "2026-02-17",
		FromName:      "Acme Corporation",
		FromAddress:   "123 Business Avenue, Suite 100\nNew York, NY 10001",
		FromEmail:     invoice.StringPtr("billing@acme.com"),
		FromPhone:     invoice.StringPtr("+1 555-123-4567"),
		ToName:        "Client Industries Ltd.",
		ToAddress:     "456 Client Street, Floor 5\nLos Angeles, CA 90001",
		ToEmail:       invoice.StringPtr("accounts@client.com"),
		Items: []invoice.LineItem{
			{
				Description: "Software Development - Phase 1",
				Quantity:    40,
				UnitPrice:   150.00,
			},
			{
				Description: "UI/UX Design Services",
				Quantity:    20,
				UnitPrice:   120.00,
			},
			{
				Description: "Project Management",
				Quantity:    10,
				UnitPrice:   100.00,
			},
			{
				Description: "Quality Assurance Testing",
				Quantity:    15,
				UnitPrice:   80.00,
			},
		},
		Notes:    invoice.StringPtr("Payment is due within 30 days. Thank you for your business!"),
		Currency: "USD",
		TaxRate:  invoice.Float64Ptr(10.0),
		Discount: invoice.Float64Ptr(500.0),
	}

	// Print calculation summary
	fmt.Printf("\nInvoice Summary:\n")
	fmt.Printf("  Invoice #:  %s\n", data.InvoiceNumber)
	fmt.Printf("  Subtotal:   $%.2f\n", data.Subtotal())
	fmt.Printf("  Discount:   $%.2f\n", data.DiscountAmount())
	fmt.Printf("  Tax (10%%):  $%.2f\n", data.TaxAmount())
	fmt.Printf("  Grand Total: $%.2f\n", data.GrandTotal())

	// Generate PDF
	fmt.Println("\nGenerating PDF...")

	pdfBytes, err := invoice.GenerateInvoicePDF(data)
	if err != nil {
		log.Fatalf("Failed to generate PDF: %v", err)
	}

	// Write to file
	outputPath := "test_output.pdf"
	if err := os.WriteFile(outputPath, pdfBytes, 0644); err != nil {
		log.Fatalf("Failed to write PDF file: %v", err)
	}

	fmt.Printf("\n✅ Success! PDF generated: %s (%d bytes)\n", outputPath, len(pdfBytes))
}
