//! VoltaInvoice Core Library
//!
//! A high-performance invoice PDF generator that compiles to both WASM (for browser)
//! and native binary (for server-side Go integration).
//!
//! # Architecture
//! - `InvoiceData`: The shared data structure (Serialize + Deserialize)
//! - `render_pdf_to_buffer`: Core PDF generation logic
//! - `generate_invoice_wasm`: WASM-bindgen export for JavaScript
//!
//! # Error Handling
//! All errors are propagated as `VoltaError` which can be serialized to JSON
//! for cross-language interop.

use genpdf::elements::{Break, LinearLayout, Paragraph, TableLayout};
use genpdf::fonts::{FontData, FontFamily};
use genpdf::style::{Color, Style};
use genpdf::{Document, Element, Margins, Size};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use wasm_bindgen::prelude::*;

// Use wee_alloc as the global allocator for smaller WASM binary
#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOC: wee_alloc::WeeAlloc = wee_alloc::WeeAlloc::INIT;

// ============================================================================
// ERROR TYPES
// ============================================================================

/// Errors that can occur during invoice generation.
/// All variants are serializable for cross-language error propagation.
#[derive(Error, Debug, Serialize, Deserialize)]
#[serde(tag = "type", content = "message")]
pub enum VoltaError {
    #[error("Invalid invoice data: {0}")]
    InvalidData(String),

    #[error("PDF generation failed: {0}")]
    PdfGeneration(String),

    #[error("Font loading failed: {0}")]
    FontError(String),

    #[error("Serialization error: {0}")]
    SerializationError(String),
}

impl From<VoltaError> for JsValue {
    fn from(err: VoltaError) -> Self {
        // Serialize error to JSON for JavaScript consumption
        let error_json = serde_json::to_string(&err).unwrap_or_else(|_| {
            format!(r#"{{"type":"SerializationError","message":"{}"}}"#, err)
        });
        JsValue::from_str(&error_json)
    }
}

// ============================================================================
// DATA STRUCTURES
// ============================================================================

/// A single line item on the invoice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineItem {
    /// Description of the product or service
    pub description: String,
    /// Quantity of items
    pub quantity: f64,
    /// Price per unit
    pub unit_price: f64,
}

impl LineItem {
    /// Calculate the total for this line item.
    #[inline]
    pub fn total(&self) -> f64 {
        self.quantity * self.unit_price
    }
}

/// Complete invoice data structure.
/// This struct is shared between WASM (JavaScript) and native (Go) targets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvoiceData {
    // Invoice metadata
    pub invoice_number: String,
    pub issue_date: String,
    pub due_date: String,

    // Sender information
    pub from_name: String,
    pub from_address: String,
    #[serde(default)]
    pub from_email: Option<String>,
    #[serde(default)]
    pub from_phone: Option<String>,

    // Recipient information
    pub to_name: String,
    pub to_address: String,
    #[serde(default)]
    pub to_email: Option<String>,

    // Line items
    pub items: Vec<LineItem>,

    // Additional fields
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default)]
    pub tax_rate: Option<f64>,
    #[serde(default)]
    pub discount: Option<f64>,
}

fn default_currency() -> String {
    "USD".to_string()
}

impl InvoiceData {
    /// Validate the invoice data before rendering.
    pub fn validate(&self) -> Result<(), VoltaError> {
        if self.invoice_number.trim().is_empty() {
            return Err(VoltaError::InvalidData(
                "Invoice number is required".to_string(),
            ));
        }
        if self.from_name.trim().is_empty() {
            return Err(VoltaError::InvalidData(
                "Sender name is required".to_string(),
            ));
        }
        if self.to_name.trim().is_empty() {
            return Err(VoltaError::InvalidData(
                "Recipient name is required".to_string(),
            ));
        }
        if self.items.is_empty() {
            return Err(VoltaError::InvalidData(
                "At least one line item is required".to_string(),
            ));
        }
        for (i, item) in self.items.iter().enumerate() {
            if item.description.trim().is_empty() {
                return Err(VoltaError::InvalidData(format!(
                    "Line item {} has empty description",
                    i + 1
                )));
            }
            if item.quantity <= 0.0 {
                return Err(VoltaError::InvalidData(format!(
                    "Line item {} has invalid quantity",
                    i + 1
                )));
            }
            if item.unit_price < 0.0 {
                return Err(VoltaError::InvalidData(format!(
                    "Line item {} has negative unit price",
                    i + 1
                )));
            }
        }
        Ok(())
    }

    /// Calculate subtotal (sum of all line items).
    pub fn subtotal(&self) -> f64 {
        self.items.iter().map(|item| item.total()).sum()
    }

    /// Calculate discount amount.
    pub fn discount_amount(&self) -> f64 {
        self.discount.unwrap_or(0.0)
    }

    /// Calculate tax amount.
    pub fn tax_amount(&self) -> f64 {
        let taxable = self.subtotal() - self.discount_amount();
        taxable * self.tax_rate.unwrap_or(0.0) / 100.0
    }

    /// Calculate grand total.
    pub fn grand_total(&self) -> f64 {
        self.subtotal() - self.discount_amount() + self.tax_amount()
    }
}

// ============================================================================
// PDF GENERATION
// ============================================================================

/// Embedded font data - Liberation Sans (similar to Arial, open source)
/// In production, you would embed the actual font bytes here.
/// For this implementation, we use genpdf's built-in fonts.
fn load_fonts() -> Result<FontFamily<FontData>, VoltaError> {
    // Use genpdf's built-in font family
    // In production, embed custom fonts using include_bytes!()
    let font_family = genpdf::fonts::from_files("./assets/fonts", "LiberationSans", None)
        .or_else(|_| {
            // Fallback: try system fonts or use built-in
            genpdf::fonts::from_files("/usr/share/fonts/truetype/liberation", "LiberationSans", None)
        })
        .or_else(|_| {
            // Windows fallback
            genpdf::fonts::from_files("C:/Windows/Fonts", "arial", None)
        })
        .map_err(|e| VoltaError::FontError(format!("Could not load fonts: {}", e)))?;

    Ok(font_family)
}

/// Format a monetary value with currency symbol.
fn format_money(amount: f64, currency: &str) -> String {
    let symbol = match currency.to_uppercase().as_str() {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "IDR" => "Rp",
        _ => "",
    };
    if currency == "IDR" || currency == "JPY" {
        format!("{}{:.0}", symbol, amount)
    } else {
        format!("{}{:.2}", symbol, amount)
    }
}

/// Render an invoice to a PDF buffer.
///
/// # Arguments
/// * `data` - The invoice data to render
///
/// # Returns
/// * `Ok(Vec<u8>)` - The PDF file as bytes
/// * `Err(VoltaError)` - If validation or rendering fails
pub fn render_pdf_to_buffer(data: &InvoiceData) -> Result<Vec<u8>, VoltaError> {
    // Validate input data
    data.validate()?;

    // Load fonts
    let font_family = load_fonts()?;

    // Create document with A4 size
    let mut doc = Document::new(font_family);
    doc.set_title(format!("Invoice {}", data.invoice_number));
    doc.set_page_size(Size::new(210, 297)); // A4 in mm
    doc.set_margins(Margins::trbl(20, 20, 20, 20));

    // Define styles
    let title_style = Style::new().with_font_size(24).bold();
    let header_style = Style::new().with_font_size(12).bold();
    let normal_style = Style::new().with_font_size(10);
    let small_style = Style::new().with_font_size(8);
    let accent_color = Color::Rgb(41, 128, 185); // Professional blue

    // ========== HEADER SECTION ==========
    let mut header = LinearLayout::vertical();

    // Invoice title
    header.push(
        Paragraph::new("INVOICE")
            .styled(title_style.with_color(accent_color))
    );
    header.push(Break::new(1));

    // Invoice number and dates
    header.push(
        Paragraph::new(format!("Invoice #: {}", data.invoice_number))
            .styled(header_style)
    );
    header.push(
        Paragraph::new(format!("Issue Date: {}", data.issue_date))
            .styled(normal_style)
    );
    header.push(
        Paragraph::new(format!("Due Date: {}", data.due_date))
            .styled(normal_style)
    );
    header.push(Break::new(2));

    doc.push(header);

    // ========== FROM / TO SECTION ==========
    let mut addresses = LinearLayout::vertical();

    // From section
    addresses.push(Paragraph::new("FROM:").styled(header_style.with_color(accent_color)));
    addresses.push(Paragraph::new(&data.from_name).styled(header_style));
    addresses.push(Paragraph::new(&data.from_address).styled(normal_style));
    if let Some(ref email) = data.from_email {
        addresses.push(Paragraph::new(email).styled(small_style));
    }
    if let Some(ref phone) = data.from_phone {
        addresses.push(Paragraph::new(phone).styled(small_style));
    }
    addresses.push(Break::new(1));

    // To section
    addresses.push(Paragraph::new("BILL TO:").styled(header_style.with_color(accent_color)));
    addresses.push(Paragraph::new(&data.to_name).styled(header_style));
    addresses.push(Paragraph::new(&data.to_address).styled(normal_style));
    if let Some(ref email) = data.to_email {
        addresses.push(Paragraph::new(email).styled(small_style));
    }
    addresses.push(Break::new(2));

    doc.push(addresses);

    // ========== LINE ITEMS TABLE ==========
    let mut table = TableLayout::new(vec![4, 1, 2, 2]); // Column proportions

    // Table header
    table.set_cell_decorator(genpdf::elements::FrameCellDecorator::new(true, true, false));

    let table_header_style = header_style.with_color(Color::Rgb(255, 255, 255));

    // Add header row
    table
        .row()
        .element(Paragraph::new("Description").styled(table_header_style.clone()).padded(2))
        .element(Paragraph::new("Qty").styled(table_header_style.clone()).padded(2))
        .element(Paragraph::new("Unit Price").styled(table_header_style.clone()).padded(2))
        .element(Paragraph::new("Total").styled(table_header_style).padded(2))
        .push()
        .map_err(|e| VoltaError::PdfGeneration(format!("Table header error: {}", e)))?;

    // Add line items
    for item in &data.items {
        table
            .row()
            .element(Paragraph::new(&item.description).styled(normal_style.clone()).padded(2))
            .element(Paragraph::new(format!("{:.2}", item.quantity)).styled(normal_style.clone()).padded(2))
            .element(Paragraph::new(format_money(item.unit_price, &data.currency)).styled(normal_style.clone()).padded(2))
            .element(Paragraph::new(format_money(item.total(), &data.currency)).styled(normal_style.clone()).padded(2))
            .push()
            .map_err(|e| VoltaError::PdfGeneration(format!("Table row error: {}", e)))?;
    }

    doc.push(table);
    doc.push(Break::new(1));

    // ========== TOTALS SECTION ==========
    let mut totals = LinearLayout::vertical();

    // Subtotal
    totals.push(
        Paragraph::new(format!(
            "Subtotal: {}",
            format_money(data.subtotal(), &data.currency)
        ))
        .styled(normal_style.clone())
    );

    // Discount (if any)
    if data.discount.is_some() && data.discount_amount() > 0.0 {
        totals.push(
            Paragraph::new(format!(
                "Discount: -{}",
                format_money(data.discount_amount(), &data.currency)
            ))
            .styled(normal_style.clone())
        );
    }

    // Tax (if any)
    if data.tax_rate.is_some() && data.tax_rate.unwrap_or(0.0) > 0.0 {
        totals.push(
            Paragraph::new(format!(
                "Tax ({:.1}%): {}",
                data.tax_rate.unwrap_or(0.0),
                format_money(data.tax_amount(), &data.currency)
            ))
            .styled(normal_style.clone())
        );
    }

    // Grand total
    totals.push(Break::new(0.5));
    totals.push(
        Paragraph::new(format!(
            "TOTAL: {}",
            format_money(data.grand_total(), &data.currency)
        ))
        .styled(title_style.with_font_size(16))
    );

    doc.push(totals);

    // ========== NOTES SECTION ==========
    if let Some(ref notes) = data.notes {
        if !notes.trim().is_empty() {
            doc.push(Break::new(2));
            doc.push(Paragraph::new("Notes:").styled(header_style));
            doc.push(Paragraph::new(notes).styled(normal_style));
        }
    }

    // ========== RENDER TO BUFFER ==========
    let mut buffer = Vec::new();
    doc.render(&mut buffer)
        .map_err(|e| VoltaError::PdfGeneration(format!("Render error: {}", e)))?;

    Ok(buffer)
}

// ============================================================================
// WASM EXPORTS
// ============================================================================

/// Initialize panic hook for better error messages in browser console.
#[wasm_bindgen(start)]
pub fn init_wasm() {
    #[cfg(feature = "console_error_panic_hook")]
    console_error_panic_hook::set_once();
}

/// Generate an invoice PDF from JSON data.
///
/// # Arguments
/// * `data` - A JavaScript object containing invoice data (will be deserialized)
///
/// # Returns
/// * `Uint8Array` containing the PDF bytes on success
/// * Throws a JavaScript error on failure (error message is JSON-serialized VoltaError)
///
/// # Example (JavaScript)
/// ```javascript
/// const pdfBytes = generate_invoice_wasm({
///     invoice_number: "INV-001",
///     issue_date: "2026-01-17",
///     due_date: "2026-02-17",
///     from_name: "Acme Corp",
///     from_address: "123 Main St",
///     to_name: "Client Inc",
///     to_address: "456 Oak Ave",
///     items: [{ description: "Consulting", quantity: 10, unit_price: 150.00 }],
///     currency: "USD"
/// });
/// ```
#[wasm_bindgen]
pub fn generate_invoice_wasm(data: JsValue) -> Result<js_sys::Uint8Array, JsValue> {
    // Deserialize from JavaScript object
    let invoice_data: InvoiceData = serde_wasm_bindgen::from_value(data)
        .map_err(|e| VoltaError::SerializationError(format!("Invalid JSON: {}", e)))?;

    // Generate PDF
    let pdf_bytes = render_pdf_to_buffer(&invoice_data)?;

    // Convert to Uint8Array for JavaScript
    let array = js_sys::Uint8Array::new_with_length(pdf_bytes.len() as u32);
    array.copy_from(&pdf_bytes);

    Ok(array)
}

/// Get the version of the VoltaInvoice library.
#[wasm_bindgen]
pub fn get_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_invoice() -> InvoiceData {
        InvoiceData {
            invoice_number: "INV-001".to_string(),
            issue_date: "2026-01-17".to_string(),
            due_date: "2026-02-17".to_string(),
            from_name: "Acme Corporation".to_string(),
            from_address: "123 Business Ave, Suite 100\nNew York, NY 10001".to_string(),
            from_email: Some("billing@acme.com".to_string()),
            from_phone: Some("+1 555-123-4567".to_string()),
            to_name: "Client Industries".to_string(),
            to_address: "456 Client Street\nLos Angeles, CA 90001".to_string(),
            to_email: Some("accounts@client.com".to_string()),
            items: vec![
                LineItem {
                    description: "Software Development - Phase 1".to_string(),
                    quantity: 40.0,
                    unit_price: 150.00,
                },
                LineItem {
                    description: "UI/UX Design".to_string(),
                    quantity: 20.0,
                    unit_price: 120.00,
                },
                LineItem {
                    description: "Project Management".to_string(),
                    quantity: 10.0,
                    unit_price: 100.00,
                },
            ],
            notes: Some("Payment is due within 30 days. Thank you for your business!".to_string()),
            currency: "USD".to_string(),
            tax_rate: Some(10.0),
            discount: Some(500.0),
        }
    }

    #[test]
    fn test_line_item_total() {
        let item = LineItem {
            description: "Test".to_string(),
            quantity: 5.0,
            unit_price: 100.0,
        };
        assert_eq!(item.total(), 500.0);
    }

    #[test]
    fn test_invoice_calculations() {
        let invoice = sample_invoice();

        // Subtotal: 40*150 + 20*120 + 10*100 = 6000 + 2400 + 1000 = 9400
        assert_eq!(invoice.subtotal(), 9400.0);

        // Discount: 500
        assert_eq!(invoice.discount_amount(), 500.0);

        // Tax: (9400 - 500) * 0.10 = 890
        assert_eq!(invoice.tax_amount(), 890.0);

        // Total: 9400 - 500 + 890 = 9790
        assert_eq!(invoice.grand_total(), 9790.0);
    }

    #[test]
    fn test_validation_empty_invoice_number() {
        let mut invoice = sample_invoice();
        invoice.invoice_number = "".to_string();
        assert!(invoice.validate().is_err());
    }

    #[test]
    fn test_validation_no_items() {
        let mut invoice = sample_invoice();
        invoice.items = vec![];
        assert!(invoice.validate().is_err());
    }

    #[test]
    fn test_validation_negative_quantity() {
        let mut invoice = sample_invoice();
        invoice.items[0].quantity = -5.0;
        assert!(invoice.validate().is_err());
    }

    #[test]
    fn test_serialization_roundtrip() {
        let invoice = sample_invoice();
        let json = serde_json::to_string(&invoice).unwrap();
        let deserialized: InvoiceData = serde_json::from_str(&json).unwrap();

        assert_eq!(invoice.invoice_number, deserialized.invoice_number);
        assert_eq!(invoice.items.len(), deserialized.items.len());
        assert_eq!(invoice.subtotal(), deserialized.subtotal());
    }

    #[test]
    fn test_format_money() {
        assert_eq!(format_money(1234.56, "USD"), "$1234.56");
        assert_eq!(format_money(1234.56, "EUR"), "€1234.56");
        assert_eq!(format_money(1000000.0, "IDR"), "Rp1000000");
    }
}
