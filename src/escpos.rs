use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::money::format_idr;

const ESC: u8 = 0x1B;
const GS: u8 = 0x1D;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaperWidth {
    Mm58,
    Mm80,
}

impl PaperWidth {
    pub fn columns(self) -> usize {
        match self {
            PaperWidth::Mm58 => 32,
            PaperWidth::Mm80 => 48,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptLineItem {
    pub name: String,
    pub qty: Decimal,
    pub unit_price: Decimal,
    pub line_total: Decimal,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptDocument {
    pub store_name: String,
    pub outlet_name: String,
    pub receipt_number: String,
    pub timestamp_label: String,
    pub cashier_name: String,
    pub items: Vec<ReceiptLineItem>,
    pub subtotal: Decimal,
    pub tax_amount: Decimal,
    pub total: Decimal,
    pub paid_amount: Decimal,
    pub change_amount: Decimal,
    pub payment_method: String,
    pub footer_message: String,
    pub paper_width: PaperWidth,
}

fn pad_pair(left: &str, right: &str, width: usize) -> String {
    let r_len = right.chars().count();
    let max_left = width.saturating_sub(r_len + 1);
    let truncated_left: String = left.chars().take(max_left).collect();
    let l_len = truncated_left.chars().count();
    let spaces = width.saturating_sub(l_len + r_len).max(1);
    format!("{truncated_left}{}{right}", " ".repeat(spaces))
}

fn truncate_to_width(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

/// Render plain text lines obeying exact 58mm (32 cols) or 80mm (48 cols) thermal widths.
pub fn render_receipt_text(doc: &ReceiptDocument) -> String {
    let w = doc.paper_width.columns();
    let sep = "-".repeat(w);
    let mut lines: Vec<String> = vec![
        truncate_to_width(&doc.store_name, w),
        truncate_to_width(&doc.outlet_name, w),
        sep.clone(),
        pad_pair("No", &doc.receipt_number, w),
        truncate_to_width(&doc.timestamp_label, w),
        pad_pair("Kasir", &doc.cashier_name, w),
        sep.clone(),
    ];

    for item in &doc.items {
        lines.push(truncate_to_width(&item.name, w));
        let qty_price = format!("{} x {}", item.qty.normalize(), format_idr(item.unit_price));
        lines.push(pad_pair(&qty_price, &format_idr(item.line_total), w));
        if let Some(note) = &item.note {
            if !note.trim().is_empty() {
                lines.push(truncate_to_width(&format!("  * {note}"), w));
            }
        }
    }

    lines.push(sep.clone());
    lines.push(pad_pair("Subtotal", &format_idr(doc.subtotal), w));
    if !doc.tax_amount.is_zero() {
        lines.push(pad_pair("Pajak", &format_idr(doc.tax_amount), w));
    }
    lines.push(pad_pair("TOTAL", &format_idr(doc.total), w));
    lines.push(pad_pair(
        &doc.payment_method,
        &format_idr(doc.paid_amount),
        w,
    ));
    lines.push(pad_pair("Kembali", &format_idr(doc.change_amount), w));
    lines.push(sep);
    if !doc.footer_message.trim().is_empty() {
        lines.push(truncate_to_width(&doc.footer_message, w));
    }
    lines.join("\n")
}

/// Build raw ESC/POS byte stream (ESC @ init, header, itemized body, GS V partial cut).
pub fn build_receipt_bytes(doc: &ReceiptDocument) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::with_capacity(512);
    // Initialize printer
    buf.extend_from_slice(&[ESC, b'@']);
    // Center bold store header
    buf.extend_from_slice(&[ESC, b'a', 1, ESC, b'E', 1]);
    buf.extend_from_slice(truncate_to_width(&doc.store_name, doc.paper_width.columns()).as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(&[ESC, b'E', 0, ESC, b'a', 0]);

    let body = render_receipt_text(doc);
    // Skip repeated store_name line in raw ESC/POS body
    for line in body.lines().skip(1) {
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
    }
    buf.extend_from_slice(b"\n\n\n");
    // Partial paper cut (GS V 66 0)
    buf.extend_from_slice(&[GS, b'V', 66, 0]);
    buf
}
