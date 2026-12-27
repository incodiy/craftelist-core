//! Dependency-free spreadsheet (XLSX OOXML), CWE-1236 sanitization,
//! and multi-page A4 landscape PDF 1.4 report exporter (`PRD-F-26`, Wave E).

use crate::pdf_payslip::pdf_escape;

/// Checks if a string is a plain signed decimal number (`-123`, `45.67`) safe as numeric cell.
pub fn is_plain_decimal(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    let body = s.strip_prefix('-').unwrap_or(s);
    if body.is_empty() {
        return false;
    }
    let mut parts = body.split('.');
    let int_part = parts.next().unwrap_or("");
    let frac_part = parts.next();
    if parts.next().is_some() {
        return false;
    }
    if int_part.is_empty() || !int_part.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    match frac_part {
        None => true,
        Some(f) => !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()),
    }
}

/// Neutralizes spreadsheet formula injection (`CWE-1236`) while preserving plain numeric decimals.
pub fn sanitize_spreadsheet_text(raw: &str) -> String {
    if is_plain_decimal(raw) {
        return raw.trim().to_owned();
    }
    let trimmed = raw.trim_start();
    let dangerous = trimmed
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r'));
    if dangerous {
        format!("'{raw}")
    } else {
        raw.to_owned()
    }
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c == '\n' || c == '\r' || c == '\t' || (c >= ' ' && c != '\u{FFFE}' && c != '\u{FFFF}') => out.push(c),
            _ => {}
        }
    }
    out
}

fn col_letters(mut idx: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn build_stored_zip(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let offset = out.len() as u32;

        // Local file header (STORE = method 0, no external deps)
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method STORE
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central directory header
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&0u16.to_le_bytes()); // method STORE
        central.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);

    // End of central directory record
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Renders a valid OOXML `.xlsx` workbook with `CWE-1236` sanitization and numeric typing.
pub fn render_xlsx_bytes(sheet_name: &str, headers: &[&str], rows: &[Vec<String>]) -> Vec<u8> {
    let clean_sheet: String = sheet_name
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | '?' | '*' | '[' | ']' | ':'))
        .take(31)
        .collect();
    let safe_sheet = if clean_sheet.trim().is_empty() { "Laporan" } else { clean_sheet.trim() };

    let mut sheet = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>",
    );

    // Header row
    sheet.push_str("<row r=\"1\">");
    for (c, h) in headers.iter().enumerate() {
        let cell_ref = format!("{}1", col_letters(c));
        let safe = xml_escape(&sanitize_spreadsheet_text(h));
        sheet.push_str(&format!("<c r=\"{cell_ref}\" t=\"inlineStr\" s=\"1\"><is><t>{safe}</t></is></c>"));
    }
    sheet.push_str("</row>");

    for (r_idx, row) in rows.iter().enumerate() {
        let excel_row = r_idx + 2;
        sheet.push_str(&format!("<row r=\"{excel_row}\">"));
        for (c, val) in row.iter().enumerate() {
            let cell_ref = format!("{}{excel_row}", col_letters(c));
            if is_plain_decimal(val) {
                sheet.push_str(&format!("<c r=\"{cell_ref}\" t=\"n\"><v>{}</v></c>", val.trim()));
            } else {
                let safe = xml_escape(&sanitize_spreadsheet_text(val));
                sheet.push_str(&format!("<c r=\"{cell_ref}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{safe}</t></is></c>"));
            }
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#;

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

    let workbook = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
         <sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
        xml_escape(safe_sheet)
    );

    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="2"><font><sz val="10"/><name val="Calibri"/></font><font><b/><sz val="10"/><name val="Calibri"/></font></fonts>
  <fills count="1"><fill><patternFill patternType="none"/></fill></fills>
  <borders count="1"><border/></borders>
  <cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" applyFont="1"/></cellXfs>
</styleSheet>"#;

    build_stored_zip(&[
        ("[Content_Types].xml", content_types.as_bytes().to_vec()),
        ("_rels/.rels", root_rels.as_bytes().to_vec()),
        ("xl/workbook.xml", workbook.into_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels.as_bytes().to_vec()),
        ("xl/styles.xml", styles.as_bytes().to_vec()),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
    ])
}

/// Renders a valid multi-page A4 landscape PDF 1.4 tabular report with exact xref offsets.
pub fn render_report_pdf(title: &str, subtitle: &str, headers: &[&str], rows: &[Vec<String>]) -> Vec<u8> {
    let rows_per_page: usize = 30;
    let max_cols = headers.len().min(8);
    let col_w = if max_cols > 0 { 760 / max_cols as i32 } else { 100 };
    let max_chars = ((col_w / 5).max(8)) as usize;

    let pages_data: Vec<&[Vec<String>]> = if rows.is_empty() {
        vec![&[][..]]
    } else {
        rows.chunks(rows_per_page).collect()
    };
    let page_count = pages_data.len();

    let mut objects: Vec<String> = Vec::new();
    // 1: Catalog, 2: Pages, 3: F1 Helvetica, 4: F2 Helvetica-Bold, 5: F3 Courier
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_owned());
    let kids: Vec<String> = (0..page_count).map(|i| format!("{} 0 R", 6 + i * 2)).collect();
    objects.push(format!("<< /Type /Pages /Count {page_count} /Kids [{}] >>", kids.join(" ")));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned());
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_owned());
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_owned());

    for (p_idx, chunk) in pages_data.iter().enumerate() {
        let mut s = String::new();
        let mut y: i32 = 555;
        let page_obj_id = 6 + p_idx * 2;
        let content_obj_id = page_obj_id + 1;

        s.push_str(&format!("BT /F2 13 Tf 1 0 0 1 40 {y} Tm ({}) Tj ET\n", pdf_escape(title)));
        y -= 16;
        s.push_str(&format!(
            "BT /F1 9 Tf 1 0 0 1 40 {y} Tm ({}  |  Halaman {}/{}) Tj ET\n",
            pdf_escape(subtitle),
            p_idx + 1,
            page_count
        ));
        y -= 10;
        s.push_str(&format!("0.6 w 40 {y} m 802 {y} l S\n"));
        y -= 14;

        for (c, h) in headers.iter().take(max_cols).enumerate() {
            let x = 40 + c as i32 * col_w;
            let txt: String = sanitize_spreadsheet_text(h).chars().take(max_chars).collect();
            s.push_str(&format!("BT /F2 7 Tf 1 0 0 1 {x} {y} Tm ({}) Tj ET\n", pdf_escape(&txt)));
        }
        y -= 6;
        s.push_str(&format!("0.3 w 40 {y} m 802 {y} l S\n"));
        y -= 12;

        if chunk.is_empty() {
            s.push_str(&format!("BT /F1 9 Tf 1 0 0 1 40 {y} Tm (Tidak ada data pada rentang filter ini.) Tj ET\n"));
        } else {
            for row in *chunk {
                for (c, val) in row.iter().take(max_cols).enumerate() {
                    let x = 40 + c as i32 * col_w;
                    let txt: String = sanitize_spreadsheet_text(val).chars().take(max_chars).collect();
                    s.push_str(&format!("BT /F3 7 Tf 1 0 0 1 {x} {y} Tm ({}) Tj ET\n", pdf_escape(&txt)));
                }
                y -= 14;
            }
        }

        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 842 595] \
             /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> \
             /Contents {content_obj_id} 0 R >>"
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{s}endstream", s.len()));
    }

    let mut pdf = Vec::from(&b"%PDF-1.4\n"[..]);
    let mut offsets = vec![0usize];
    for (idx, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", idx + 1).as_bytes());
    }
    let xref_start = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n", objects.len() + 1)
            .as_bytes(),
    );
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutralizes_cwe1236_formulas_and_preserves_plain_decimals() {
        assert_eq!(sanitize_spreadsheet_text("=SUM(A1:A2)"), "'=SUM(A1:A2)");
        assert_eq!(sanitize_spreadsheet_text("+cmd|' /C calc'!A0"), "'+cmd|' /C calc'!A0");
        assert_eq!(sanitize_spreadsheet_text("-cmd|' /C calc'!A0"), "'-cmd|' /C calc'!A0");
        assert_eq!(sanitize_spreadsheet_text("@SUM(1+1)"), "'@SUM(1+1)");
        assert_eq!(sanitize_spreadsheet_text("-55000.50"), "-55000.50");
        assert_eq!(sanitize_spreadsheet_text("125000"), "125000");
        assert_eq!(sanitize_spreadsheet_text("Roti Sobek Keju"), "Roti Sobek Keju");
    }

    #[test]
    fn renders_valid_xlsx_zip_and_multipage_pdf() {
        let rows: Vec<Vec<String>> = (0..35)
            .map(|i| vec![format!("ORD-{i:03}"), "=EVIL()".to_owned(), "-12500.00".to_owned()])
            .collect();
        let xlsx = render_xlsx_bytes("Penjualan", &["order_no", "notes", "delta"], &rows);
        assert!(xlsx.starts_with(b"PK\x03\x04"));
        let txt = String::from_utf8_lossy(&xlsx);
        assert!(txt.contains("xl/worksheets/sheet1.xml"));
        assert!(txt.contains("&apos;=EVIL()"));
        assert!(txt.contains("<v>-12500.00</v>"));

        let pdf = render_report_pdf("Laporan Penjualan", "Periode 2026-12", &["order_no", "notes", "delta"], &rows);
        let pdf_txt = String::from_utf8_lossy(&pdf);
        assert!(pdf_txt.starts_with("%PDF-1.4"));
        assert!(pdf_txt.contains("/Count 2"));
        assert!(pdf_txt.contains("%%EOF"));
        assert!(pdf_txt.contains("'=EVIL\\(\\)"));
    }
}
