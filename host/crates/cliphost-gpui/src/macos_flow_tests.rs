use super::*;

#[test]
fn macos_flow_keeps_shared_presets_and_rejects_unimplemented_recipes() {
    let profile = Profile::default();
    profile.validate().unwrap();
    assert_eq!(profile.rows.len(), 12);
    for row in &profile.rows {
        let p = BUILTIN_PRESETS.iter().find(|p| p.id == row.id).unwrap();
        let plan = row.plan().unwrap();
        assert_eq!(p.recipe, plan.recipe());
        assert_eq!(plan.recipe().pack().unwrap(), row.code);
        assert_eq!(row.key, 0);
        assert!(row.enabled && !row.title().is_empty() && !plan.summary().is_empty());
    }
    for source in [Source::CurrentScreen, Source::Region, Source::LastRegion] {
        for output in Output::ALL {
            for edit in [true, false] {
                let plan = Plan {
                    output,
                    source,
                    edit,
                    keep_history: !output.recognition(),
                };
                assert!(!output.label().is_empty());
                assert_eq!(Plan::checked(plan.recipe()), Some(plan));
                assert_eq!(
                    output.copies(),
                    !matches!(
                        output,
                        Output::Pin | Output::Save | Output::SavePin | Output::Open
                    )
                );
                if output.saves() {
                    let quiet = Plan {
                        keep_history: false,
                        ..plan
                    };
                    assert_eq!(Plan::checked(quiet.recipe()), Some(quiet));
                }
            }
        }
    }
    for source in [Source::AllScreens, Source::ActiveWindow] {
        assert!(Plan::checked(QuickRecipe {
            source,
            ..Default::default()
        })
        .is_none());
    }
    for steps in [
        [Some(Step::QuickSave), Some(Step::CopyImage), None],
        [Some(Step::Pin), Some(Step::CopyImage), None],
        [Some(Step::QrCopy), Some(Step::CopyImage), None],
        [Some(Step::TranslatePin), None, None],
        [None, Some(Step::Pin), None],
        [Some(Step::TableCopy), None, None],
    ] {
        assert!(Plan::checked(QuickRecipe {
            steps,
            ..Default::default()
        })
        .is_none());
    }
}

#[test]
fn macos_flow_preserves_order_and_custom_actions_and_invalidates_old_commands() {
    let initial = Profile::default();
    let mut row = initial.new_action().unwrap();
    row.name = "记录 · 🎯".into();
    row.key = 1;
    row.code = Plan {
        source: Source::LastRegion,
        output: Output::CopySavePin,
        keep_history: false,
        edit: true,
    }
    .recipe()
    .pack()
    .unwrap();
    let p = initial.revised(None, Some(row.clone())).unwrap();
    assert_eq!(Profile::load(&serde_json::to_vec(&p).unwrap()).unwrap(), p);
    assert!(initial.revised(Some(&row), None).is_err());
    assert!(p.revised(Some(&p.rows[0]), None).is_err());
    assert!(p.revised(None, Some(row.clone())).is_err());
    let command = FIRST + (p.rows.len() - 1) as u32;
    assert_eq!(p.resolve(command, 2, 2), row.plan());
    assert!(p.resolve(command, 1, 2).is_none());
    assert!(p.resolve(FIRST - 1, 2, 2).is_none());
    assert!(p.resolve(LAST + 1, 2, 2).is_none());
    let mut off = row.clone();
    off.enabled = false;
    let disabled = p.revised(Some(&row), Some(off.clone())).unwrap();
    assert!(disabled.resolve(command, 3, 3).is_none());
    assert!(disabled.revised(Some(&row), None).is_err());
    assert_eq!(disabled.revised(Some(&off), None).unwrap(), initial);
}

#[test]
fn macos_flow_bounds_names_shortcuts_and_documents() {
    let initial = Profile::default();
    for raw in [b"{}".as_slice(), b"not a profile", &vec![0; LIMIT + 1]] {
        assert!(Profile::load(raw).is_err());
    }
    for name in [
        "",
        "  ",
        "A\nB",
        "\u{2067}sample",
        "\u{200b}",
        "X\u{00ad}",
        "X\u{2060}",
        "\u{200d}\u{fe0f}",
        "截图",
        "截图\u{200d}",
        "Cap\u{fe0f}ture",
        &"字".repeat(90),
    ] {
        let mut row = initial.new_action().unwrap();
        row.name = name.into();
        assert!(initial.revised(None, Some(row)).is_err());
    }
    let mut emoji = initial.new_action().unwrap();
    emoji.name = "开发 👩‍💻".into();
    let profile = initial.revised(None, Some(emoji)).unwrap();
    let bytes = serde_json::to_vec(&profile).unwrap();
    assert_eq!(
        Profile::load(&bytes).unwrap().rows.last().unwrap().name,
        "开发 👩‍💻"
    );
    let mut next = initial.clone();
    for i in 1..=51 {
        let mut row = next.new_action().unwrap();
        row.name = format!("action-{i}");
        next = next.revised(None, Some(row)).unwrap();
    }
    assert!(next.new_action().is_none());
    let mut flags = gpui::Modifiers {
        platform: true,
        alt: true,
        ..Default::default()
    };
    assert_eq!(key_code("a", &flags), Some(1));
    assert_eq!(chord(1).as_deref(), Some("⌥⌘A"));
    flags.control = true;
    flags.shift = true;
    assert_eq!(key_code("9", &flags), Some(216));
    assert_eq!(chord(216).as_deref(), Some("⌃⌥⇧⌘9"));
    flags.platform = false;
    assert!(key_code("p", &flags).is_none());
    assert!(key_code("🎯", &flags).is_none());
    for key in [14, 217, u16::MAX] {
        let mut p = initial.clone();
        p.rows[0].key = key;
        assert!(p.validate().is_err());
    }
    next.rows[0].key = 1;
    next.rows[1].key = 1;
    assert!(next.validate().is_err());
    next.rows[0].enabled = false;
    next.validate().unwrap();
    next.rows[1].code = 0;
    assert!(next.validate().is_err());
}
