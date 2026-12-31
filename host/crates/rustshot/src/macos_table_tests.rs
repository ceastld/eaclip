use super::*;
use serde_json::json;

#[test]
fn macos_table_markdown_escapes_reviewed_cells_and_preserves_formula_guards() {
    let wire = "编号\t金额\t说明\n0012\t-12.50\t\n'=B2\t'@item\t ![图](x)|<&>\\\" \n";
    let mut result = Vec::<u8>::new();
    unsafe extern "C" fn collect(ctx: *mut c_void, bytes: *const u8, len: usize) {
        let output = unsafe { &mut *ctx.cast::<Vec<u8>>() };
        output.extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, len) });
    }
    assert!(unsafe {
        rustshot_macos_table_markdown(
            wire.as_ptr(),
            wire.len(),
            3,
            3,
            std::ptr::from_mut(&mut result).cast(),
            Some(collect),
        )
    });
    assert_eq!(
        String::from_utf8(result).unwrap(),
        concat!(
            "| 编号 | 金额 | 说明 |\n| --- | --- | --- |\n",
            "| 0012 | -12.50 |  |\n",
            "| '=B2 | '@item | &nbsp;!&#91;图&#93;(x)\\|&lt;&amp;&gt;\\\\\"&nbsp; |"
        )
    );
    assert_eq!(reviewed_markdown(b"\n", 1, 1).unwrap(), "|  |\n| --- |");
    assert_eq!(
        reviewed_markdown(b"\ta\t\n", 1, 3).unwrap(),
        "|  | a |  |\n| --- | --- | --- |"
    );
}

#[test]
fn macos_table_markdown_rejects_invalid_shape_controls_and_excess_bytes() {
    for (wire, rows, columns) in [
        (&b""[..], 1, 1),
        (b"one", 1, 1),
        (b"one\ttwo\n", 1, 1),
        (b"one\ttwo\nthree\n", 2, 2),
        (b"\n", 2, 1),
        (b"\n\n", 1, 1),
        (b"\n", 0, 1),
        (b"\n", 257, 1),
        (b"\n", 1, 0),
        (b"\n", 1, 17),
        (b"\xff\n", 1, 1),
        (b"\0\n", 1, 1),
        (b"\r\n", 1, 1),
        ("A\u{2028}B\n".as_bytes(), 1, 1),
    ] {
        assert!(reviewed_markdown(wire, rows, columns).is_none());
    }
    let full = format!("'= {}\t\n", "x".repeat(MAX_CELL_BYTES - 2));
    let table = full.repeat(MAX_ROWS);
    assert!(reviewed_markdown(table.as_bytes(), MAX_ROWS, 2).is_some());
    let oversized = table.replacen("\t\n", "\tx\n", 1);
    assert!(reviewed_markdown(oversized.as_bytes(), MAX_ROWS, 2).is_none());
    let long_cell = format!("{}\n", "x".repeat(MAX_CELL_BYTES + 1));
    assert!(reviewed_markdown(long_cell.as_bytes(), 1, 1).is_none());
}

unsafe extern "C" fn receive(ctx: *mut c_void, bytes: *const u8, len: usize) {
    let received = unsafe { &mut *ctx.cast::<Option<Rows>>() };
    assert!(received.is_none());
    *received = serde_json::from_slice(unsafe { std::slice::from_raw_parts(bytes, len) }).ok();
}

fn run(input: serde_json::Value, width: u32, height: u32, pixels: &[u8]) -> Option<Rows> {
    let data = serde_json::to_vec(&input).unwrap();
    let mut result: Option<Rows> = None;
    let status = unsafe {
        rustshot_macos_table_data(
            data.as_ptr(),
            data.len(),
            pixels.as_ptr(),
            pixels.len(),
            width,
            height,
            std::ptr::from_mut(&mut result).cast(),
            Some(receive),
        )
    };
    assert_eq!(status == 0, result.is_some());
    result
}

#[test]
fn macos_table_sorts_columns_and_preserves_blanks_zeros_and_quotes() {
    let bgra = vec![255; 200 * 140 * 4];
    let rows = run(
        json!([
            ["数量", [120, 10, 40, 20], []],
            ["0012", [120, 50, 40, 20], []],
            ["商品", [10, 10, 40, 20], []],
            ["A \"B\"", [10, 50, 40, 20], []],
            ["甲", [10, 90, 40, 20], []],
        ]),
        200,
        140,
        &bgra,
    )
    .unwrap();
    assert_eq!(rows, [["商品", "数量"], ["A \"B\"", "0012"], ["甲", ""]]);
}

#[test]
fn macos_table_requires_measured_separation_for_two_rows() {
    let bgra = vec![255; 200 * 140 * 4];
    let input = json!([
        ["Code", [10, 10, 40, 20], []],
        ["Rate", [120, 10, 40, 20], []],
        ["012", [10, 50, 40, 20], []],
        ["-3.5%", [120, 50, 40, 20], []],
    ]);
    let rows = run(input, 200, 140, &bgra).unwrap();
    assert_eq!(rows, [["Code", "Rate"], ["012", "-3.5%"]]);
    let unmeasured = json!([
        ["A     B", [10, 10, 150, 20], []],
        ["C     D", [10, 50, 150, 20], []],
        ["E     F", [10, 90, 150, 20], []],
    ]);
    assert!(run(unmeasured, 200, 140, &bgra).is_none());
}

#[test]
fn macos_table_measured_words_split_inline_columns_without_losing_inner_spaces() {
    let bgra = vec![255; 200 * 140 * 4];
    let input: Vec<_> = [("A B", "001"), ("C D", "002"), ("E F", "003")]
        .into_iter()
        .enumerate()
        .map(|(i, (left, right))| {
            let y = 10 + i * 40;
            json!([
                format!("{left} {right}"),
                [10, y, 150, 20],
                [[left, [10, y, 40, 20]], [right, [120, y, 40, 20]]]
            ])
        })
        .collect();
    let rows = run(serde_json::Value::Array(input), 200, 140, &bgra).unwrap();
    assert_eq!(rows, [["A B", "001"], ["C D", "002"], ["E F", "003"]]);
}

#[test]
fn macos_table_uses_visible_rules_for_merged_headers_and_empty_slots() {
    let mut pixels = vec![255; 161 * 101 * 4];
    for y in 5..=85 {
        for x in 5..=155 {
            if matches!(y, 5 | 45 | 85) || matches!(x, 5 | 155) || (x == 80 && y >= 45) {
                let i = (y * 161 + x) * 4;
                pixels[i..i + 3].fill(0);
            }
        }
    }
    let rows = run(
        json!([
            ["合并", [20, 10, 110, 20], []],
            ["左", [20, 50, 25, 20], []],
            ["右", [110, 50, 25, 20], []],
        ]),
        161,
        101,
        &pixels,
    )
    .unwrap();
    assert_eq!(rows, [["合并", ""], ["左", "右"]]);
}

#[test]
fn macos_table_rejects_paragraphs_invalid_geometry_and_incomplete_buffers() {
    let pixels = vec![255; 200 * 140 * 4];
    assert!(run(
        json!([
            ["段落一", [10, 10, 140, 20], []],
            ["段落二", [10, 50, 120, 20], []],
            ["结尾", [10, 90, 40, 20], []]
        ]),
        200,
        140,
        &pixels
    )
    .is_none());
    for row in [
        json!(["x", [u32::MAX, 10, 40, 20], []]),
        json!(["x", [190, 10, 40, 20], []]),
        json!(["ab", [10, 10, 40, 20], [["a", [10, 10, 10, 20]]]]),
        json!([
            "ab",
            [10, 10, 40, 20],
            [["b", [10, 10, 10, 20]], ["a", [20, 10, 10, 20]]]
        ]),
        json!(["ab", [10, 10, 40, 20], [["ab", [8, 10, 40, 20]]]]),
        json!(["a\tb", [10, 10, 40, 20], []]),
        json!(["a\nb", [10, 10, 40, 20], []]),
        json!(["a\u{202e}b", [10, 10, 40, 20], []]),
        json!(["", [10, 10, 40, 20], []]),
        json!(["x".repeat(65537), [10, 10, 40, 20], []]),
    ] {
        let data = serde_json::to_vec(&json!([row, ["z", [120, 10, 40, 20], []]])).unwrap();
        assert!(observations(&data, 200, 140).is_none());
    }
    for (w, h, data) in [
        (200, 140, &pixels[..pixels.len() - 1]),
        (u32::MAX, 140, &pixels[..]),
        (200, 0, &pixels[..]),
    ] {
        assert!(run(json!([]), w, h, data).is_none());
    }
    #[cfg(target_os = "macos")]
    assert!(recognize_table(b"not an image").is_err());
}
