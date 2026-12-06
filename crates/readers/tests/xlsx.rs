//! An .xlsx workbook is read as the CSV it would save as: row N is line N, dates styled as dates become ISO dates,
//! numbers keep Excel's 15 digits, and anything that cannot be read honestly is refused. The workbooks are made up
//! (tests/xlsx/make.py writes them).

use std::path::Path;

use readers::xlsx::to_csv;

fn csv_of(name: &str) -> Result<Option<String>, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/xlsx")
        .join(name);
    let bytes = std::fs::read(path).expect("the test workbook exists");
    to_csv(&bytes).map(|o| o.map(|b| String::from_utf8(b).expect("CSV out is UTF-8")))
}

#[test]
fn a_statement_reads_row_for_row_with_dates_strings_and_numbers() {
    let csv = csv_of("statement.xlsx").unwrap().unwrap();
    assert_eq!(
        csv,
        "Date,Description,Amount\n\
         2026-11-02,\"STRIPE TRANSFER, PAYOUT\",1748.6\n\
         2026-11-03,\"TRANSFER \"\"PO-2\"\"\",920.15\n\
         \n\
         2026-11-06,PAPER LANTERN SUPPLY,-84.2\n\
         2026-11-30,MONTHLY ACCOUNT FEE,-12\n\
         ,reconciled,TRUE\n"
    );
}

#[test]
fn a_card_export_keeps_its_columns() {
    let csv = csv_of("card-positive.xlsx").unwrap().unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        lines[0],
        "Transaction Date,Post Date,Description,Category,Type,Amount"
    );
    assert_eq!(
        lines[1],
        "2026-11-01,2026-11-02,MEALKIT WEEKLY,Shopping,Sale,62.99"
    );
    assert_eq!(
        lines[3],
        "2026-11-06,2026-11-07,CLOUDBOX STORAGE,Shopping,Return,-2.99"
    );
}

#[test]
fn the_1904_date_system_is_read() {
    assert_eq!(
        csv_of("date1904.xlsx").unwrap().unwrap(),
        "Date,Amount\n2026-11-02,10\n"
    );
}

#[test]
fn two_visible_sheets_are_refused_with_their_names() {
    let e = csv_of("two-sheets.xlsx").unwrap_err();
    assert!(e.contains("2 sheets (\"November\", \"Notes\")"), "{e}");
    assert!(e.contains("save the sheet to read"), "{e}");
}

#[test]
fn a_password_protected_workbook_is_refused() {
    let e = csv_of("password.xlsx").unwrap_err();
    assert!(e.contains("password"), "{e}");
}

#[test]
fn a_zip_with_no_workbook_inside_is_left_to_the_readers() {
    assert_eq!(csv_of("not-a-workbook.zip"), Ok(None));
}

#[test]
fn a_workbook_whose_parts_expand_past_the_cap_is_refused() {
    // A central directory that claims a 1 GiB part: refused before anything is inflated.
    let mut bytes =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/xlsx/statement.xlsx"))
            .unwrap();
    let cd = (0..bytes.len() - 4)
        .rev()
        .filter(|&i| bytes[i..i + 4] == [0x50, 0x4b, 0x01, 0x02])
        .collect::<Vec<_>>();
    for at in cd {
        bytes[at + 24..at + 28].copy_from_slice(&(1u32 << 30).to_le_bytes());
    }
    let e = to_csv(&bytes).unwrap_err();
    assert!(e.contains("too large"), "{e}");
}

#[test]
fn a_formula_with_no_saved_value_is_refused_naming_the_cell() {
    let e = csv_of("formula-no-value.xlsx").unwrap_err();
    assert!(e.contains("cell D7"), "{e}");
    assert!(e.contains("formula with no saved value"), "{e}");
}

#[test]
fn an_error_cell_passes_through_as_its_text() {
    let csv = csv_of("error-amount.xlsx").unwrap().unwrap();
    assert_eq!(
        csv,
        "Date,Description,Amount\n2026-11-02,SPLIT FEE,#DIV/0!\n"
    );
}
