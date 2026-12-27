//! Dependency-free PDF 1.4 single-page payslip generator (`PRD-F-30`, `ADR-024`).

use rust_decimal::Decimal;

#[derive(Debug, Clone)]
pub struct PayslipPdfData {
    pub tenant_name: String,
    pub period_label: String,
    pub run_kind: String,
    pub employee_code: String,
    pub employee_name: String,
    pub department_name: String,
    pub job_position_name: String,
    pub ptkp_status: String,
    pub tax_method: String,
    pub gross_pay: Decimal,
    pub bpjs_company: Decimal,
    pub bpjs_employee: Decimal,
    pub pph21_ter: Decimal,
    pub cash_advance_deduction: Decimal,
    pub other_deductions: Decimal,
    pub net_pay: Decimal,
    pub lines: Vec<(String, String, Decimal)>,
}

pub(crate) fn pdf_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let safe = match ch {
            '•' | '·' => '-',
            '–' | '—' => '-',
            '\\' => {
                out.push_str("\\\\");
                continue;
            }
            '(' => {
                out.push_str("\\(");
                continue;
            }
            ')' => {
                out.push_str("\\)");
                continue;
            }
            c if c.is_ascii() && !c.is_ascii_control() => c,
            _ => ' ',
        };
        out.push(safe);
    }
    out
}

fn fmt_idr(val: Decimal) -> String {
    let rounded = val.round_dp(0).to_string();
    let (neg, digits) = match rounded.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, rounded.as_str()),
    };
    let mut rev = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            rev.push('.');
        }
        rev.push(ch);
    }
    let formatted: String = rev.chars().rev().collect();
    if neg {
        format!("-Rp {formatted}")
    } else {
        format!("Rp {formatted}")
    }
}

/// Renders a valid single-page A4 PDF 1.4 payslip with exact byte-offset xref table.
pub fn render_payslip_pdf(data: &PayslipPdfData) -> Vec<u8> {
    let mut stream = String::new();
    let mut y: i32 = 790;
    let push_text = |buf: &mut String, font: &str, size: i32, x: i32, y_pos: i32, txt: &str| {
        buf.push_str(&format!(
            "BT /{font} {size} Tf 1 0 0 1 {x} {y_pos} Tm ({}) Tj ET\n",
            pdf_escape(txt)
        ));
    };

    push_text(&mut stream, "F2", 16, 48, y, &data.tenant_name);
    y -= 20;
    push_text(&mut stream, "F1", 11, 48, y, &format!("SLIP GAJI - {} ({})", data.period_label, data.run_kind));
    y -= 18;
    stream.push_str(&format!("0.5 w 48 {y} m 547 {y} l S\n"));
    y -= 18;

    push_text(&mut stream, "F1", 10, 48, y, &format!("Kode / Nama : {} - {}", data.employee_code, data.employee_name));
    y -= 15;
    push_text(&mut stream, "F1", 10, 48, y, &format!("Unit / Peran: {} / {}", data.department_name, data.job_position_name));
    y -= 15;
    push_text(&mut stream, "F1", 10, 48, y, &format!("PTKP / Pajak: {} / {}", data.ptkp_status, data.tax_method));
    y -= 20;
    stream.push_str(&format!("0.5 w 48 {y} m 547 {y} l S\n"));
    y -= 18;

    push_text(&mut stream, "F2", 10, 48, y, "KOMPONEN RINCIAN");
    push_text(&mut stream, "F2", 10, 390, y, "NOMINAL");
    y -= 16;

    for (code, kind, amount) in data.lines.iter().take(18) {
        push_text(&mut stream, "F3", 9, 48, y, &format!("{code:<24} [{kind}]"));
        push_text(&mut stream, "F3", 9, 390, y, &format!("{:>16}", fmt_idr(*amount)));
        y -= 14;
    }

    y -= 8;
    stream.push_str(&format!("0.5 w 48 {y} m 547 {y} l S\n"));
    y -= 18;

    let summary = [
        ("Penghasilan Bruto", data.gross_pay),
        ("Potongan BPJS Karyawan", data.bpjs_employee),
        ("PPh 21 (TER / Pasal 17)", data.pph21_ter),
        ("Cicilan Kasbon", data.cash_advance_deduction),
        ("Potongan Lainnya", data.other_deductions),
        ("Kontribusi BPJS Perusahaan (info)", data.bpjs_company),
    ];
    for (label, val) in summary {
        push_text(&mut stream, "F1", 10, 48, y, label);
        push_text(&mut stream, "F3", 10, 390, y, &format!("{:>16}", fmt_idr(val)));
        y -= 16;
    }

    y -= 6;
    stream.push_str(&format!("1 w 48 {y} m 547 {y} l S\n"));
    y -= 20;
    push_text(&mut stream, "F2", 12, 48, y, "TAKE HOME PAY (GAJI BERSIH)");
    push_text(&mut stream, "F2", 12, 390, y, &fmt_idr(data.net_pay));

    y -= 36;
    push_text(&mut stream, "F1", 8, 48, y, "Dokumen dibuat otomatis oleh Craftelist Payroll System. Bersifat rahasia (aset privat).");

    let stream_bytes = stream.as_bytes();
    let mut pdf = Vec::with_capacity(stream_bytes.len() + 1024);
    pdf.extend_from_slice(b"%PDF-1.4\n");

    let mut offsets = vec![0usize];
    let objects: Vec<String> = vec![
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_owned(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_owned(),
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R /F2 5 0 R /F3 6 0 R >> >> /Contents 7 0 R >>\nendobj\n".to_owned(),
        "4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_owned(),
        "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>\nendobj\n".to_owned(),
        "6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>\nendobj\n".to_owned(),
    ];
    for obj in objects {
        offsets.push(pdf.len());
        pdf.extend_from_slice(obj.as_bytes());
    }
    offsets.push(pdf.len());
    pdf.extend_from_slice(
        format!(
            "7 0 obj\n<< /Length {} >>\nstream\n",
            stream_bytes.len()
        )
        .as_bytes(),
    );
    pdf.extend_from_slice(stream_bytes);
    pdf.extend_from_slice(b"endstream\nendobj\n");

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_pdf14_header_and_xref() {
        let bytes = render_payslip_pdf(&PayslipPdfData {
            tenant_name: "Oven Ibu Bakery".to_owned(),
            period_label: "2026-12".to_owned(),
            run_kind: "REGULAR".to_owned(),
            employee_code: "EMP-001".to_owned(),
            employee_name: "Budi Santoso".to_owned(),
            department_name: "Produksi".to_owned(),
            job_position_name: "Head Baker".to_owned(),
            ptkp_status: "K/1".to_owned(),
            tax_method: "PP58_TER".to_owned(),
            gross_pay: Decimal::from(6_000_000),
            bpjs_company: Decimal::from(582_000),
            bpjs_employee: Decimal::from(240_000),
            pph21_ter: Decimal::from(0),
            cash_advance_deduction: Decimal::from(500_000),
            other_deductions: Decimal::ZERO,
            net_pay: Decimal::from(5_260_000),
            lines: vec![("BASE_SALARY".to_owned(), "EARNING".to_owned(), Decimal::from(5_500_000))],
        });
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        let txt = String::from_utf8_lossy(&bytes);
        assert!(txt.contains("xref"));
        assert!(txt.contains("%%EOF"));
        assert!(txt.contains("EMP-001 - Budi Santoso"));
        assert!(txt.contains("Rp 5.260.000"));
    }
}
