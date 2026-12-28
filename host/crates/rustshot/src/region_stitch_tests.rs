use super::*;

fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn sample(r: Rect) -> Result<Image> {
    let mut bgra = Vec::new();
    for y in r.y..r.y + r.height {
        for x in r.x..r.x + r.width {
            bgra.extend([x as u8, y as u8, 90, 128]);
        }
    }
    Ok(Image {
        width: r.width,
        height: r.height,
        bgra,
        readback_ms: 1.,
    })
}

#[test]
fn horizontal_and_vertical_preserve_screen_order_and_remove_gaps() {
    let first = rect(10, 10, 4, 4);
    for (last, size) in [(rect(30, 10, 4, 4), (8, 4)), (rect(10, 30, 4, 4), (4, 8))] {
        let image = plan(&[(last, true), (first, true)])
            .unwrap()
            .render(sample)
            .unwrap();
        assert_eq!((image.width, image.height), size);
        assert_eq!(&image.bgra[..4], &[10, 10, 90, 128]);
        assert_eq!(
            &image.bgra[image.bgra.len() - 4..],
            &[last.x as u8 + 3, last.y as u8 + 3, 90, 128]
        );
        assert_eq!(image.readback_ms, 2.);
    }
}

#[test]
fn offset_rows_columns_and_grids_keep_orientation_when_packing_costs_tie() {
    let first = rect(10, 10, 4, 4);
    let right = rect(30, 9, 4, 4);
    let below = rect(9, 30, 4, 4);
    let corner = rect(29, 31, 4, 4);
    for (row_major, size) in [
        (vec![first, right], (8, 4)),
        (vec![first, below], (4, 8)),
        (vec![first, right, below, corner], (8, 8)),
    ] {
        let ops: Vec<_> = row_major.iter().rev().map(|&r| (r, true)).collect();
        let image = plan(&ops).unwrap().render(sample).unwrap();
        assert_eq!((image.width, image.height), size);
        for (i, r) in row_major.iter().enumerate() {
            let columns = image.width as usize / 4;
            let offset = (i / columns * image.width as usize + i % columns) * 16;
            assert_eq!(&image.bgra[offset..offset + 2], &[r.x as u8, r.y as u8]);
        }
    }
}

#[test]
fn overlap_is_read_once_and_a_full_cut_splits_the_block() {
    let ops = [(rect(0, 0, 7, 4), true), (rect(3, 0, 7, 4), true)];
    let merged = plan(&ops).unwrap();
    assert_eq!(
        merged.selected().collect::<Vec<_>>(),
        vec![Rect::full(10, 4)]
    );
    let cut = plan(&[ops[0], ops[1], (rect(4, 0, 2, 4), false)]).unwrap();
    let image = cut.render(sample).unwrap();
    assert_eq!((image.width, image.height), (8, 4));
    assert_eq!(&image.bgra[12..20], &[3, 0, 90, 128, 6, 0, 90, 128]);
}

#[test]
fn hole_stays_transparent_and_later_additions_restore_only_selected_pixels() {
    let ops = [
        (Rect::full(7, 7), true),
        (rect(1, 1, 5, 5), false),
        (rect(3, 3, 1, 1), true),
    ];
    let image = plan(&ops).unwrap().render(sample).unwrap();
    assert_eq!((image.width, image.height), (7, 7));
    for (i, pixel) in image.bgra.chunks_exact(4).enumerate() {
        let (x, y) = (i as u8 % 7, i as u8 / 7);
        let inside = x == 0 || x == 6 || y == 0 || y == 6 || (x, y) == (3, 3);
        assert_eq!(pixel, if inside { [x, y, 90, 128] } else { [0; 4] });
    }
}

#[test]
fn variable_width_lines_fit_without_scaling_or_unused_space() {
    let ops = [
        (rect(160, 10, 3, 3), true),
        (rect(10, 11, 3, 3), true),
        (rect(70, 60, 6, 2), true),
    ];
    let image = plan(&ops).unwrap().render(sample).unwrap();
    assert_eq!((image.width, image.height), (6, 5));
    assert_eq!(&image.bgra[..4], &[10, 11, 90, 128]);
    assert_eq!(&image.bgra[12..16], &[160, 10, 90, 128]);
    assert_eq!(&image.bgra[72..76], &[70, 60, 90, 128]);
    assert!(image.bgra.chunks_exact(4).all(|p| p[3] == 128));
}

#[test]
fn equally_dense_layout_avoids_an_extreme_strip() {
    let ops: Vec<_> = (0..6).map(|i| (rect(10 * i, 0, 2, 2), true)).collect();
    let p = plan(&ops).unwrap();
    assert_eq!(p.width * p.height, 24);
    assert_eq!(p.width.max(p.height), 6);
}

#[test]
fn nearly_aligned_text_rows_do_not_turn_into_one_extremely_wide_line() {
    let ops = [
        (rect(2, 10, 101, 10), true),
        (rect(2, 40, 102, 10), true),
        (rect(2, 60, 100, 10), true),
    ];
    let p = plan(&ops).unwrap();
    assert_eq!((p.width, p.height), (102, 30));
}

#[test]
fn many_cuts_can_fragment_a_single_selection_into_a_grid() {
    let mut ops = vec![(Rect::full(31, 31), true)];
    for i in (1..31).step_by(2) {
        ops.extend([(rect(i, 0, 1, 31), false), (rect(0, i, 31, 1), false)]);
    }
    let image = plan(&ops).unwrap().render(sample).unwrap();
    assert_eq!((image.width, image.height), (16, 16));
    for (i, pixel) in image.bgra.chunks_exact(4).enumerate() {
        assert_eq!(pixel, [i as u8 % 16 * 2, i as u8 / 16 * 2, 90, 128]);
    }
}

#[test]
fn empty_selection_is_previewable_and_invalid_inputs_fail_before_output() {
    let r = Rect::full(8, 8);
    for p in [plan(&[]).unwrap(), plan(&[(r, true), (r, false)]).unwrap()] {
        assert_eq!((p.width, p.height, p.selected().count()), (0, 0, 0));
        assert!(p.render(|_| panic!("empty plan read")).is_err());
    }
    assert!(plan(&[(r, true); MAX_REGIONS + 1]).is_err());
    assert!(plan(&[(rect(u32::MAX, 0, 1, 1), true)]).is_err());
    assert!(plan(&[(Rect::full(8192, 8192), true)]).is_err());
    let p = plan(&[(r, true)]).unwrap();
    assert!(p.render(|_| sample(Rect::full(1, 1))).is_err());
    assert!(p
        .render(|r| {
            let mut image = sample(r)?;
            image.bgra.pop();
            Ok(image)
        })
        .is_err());
}
