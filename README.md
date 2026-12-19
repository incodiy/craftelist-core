# `craftelist-core` — Pure Rust Shared Domain Engine

Modul inti bisnis deterministik untuk seluruh platform Craftelist (`craftelist-api` Cloud dan `apps/desktop` Tauri v2), serta menjadi acuan paritas `Rp 0` *drift* bagi klien Flutter melalui **Golden JSON Test Vectors** (`ADR-002`, `ADR-006`, `ADR-007`).

## Modul
- `money`: utilitas pembulatan `rust_decimal` (`MidpointAwayFromZero`), pemformatan Rupiah (`Rp 35.027`), dan guard aritmatika aman.
- `hpp`: kalkulator *Full-Costing HPP Simulasi*, ekspansi 1-level `SUB_RECIPE` (menolak sarang bertingkat), substitusi bahan non-destruktif, dan deteksi *margin erosion* (`SP-06`).
- `fefo`: alokasi lot stok *First-Expired First-Out*, penyerapan sisa pembulatan lot terakhir (`0g == Rp 0`, `ADR-015`), serta perhitungan `Direct COGS Aktual` / beban gagal produksi total (`Actual Yield = 0`, `ADR-017`).
- `state_machine`: penjaga transisi status eksplisit untuk `OrderStatus` dan `ProductionBatchStatus` (`ADR-017`).
- `escpos`: generator struk termal ESC/POS (`58mm` / 32 kolom dan `80mm` / 48 kolom).

## Verifikasi Mandiri
```powershell
cargo fmt --all -- --check
cargo clippy -p craftelist-core --all-targets -- -D warnings
cargo test -p craftelist-core
```
