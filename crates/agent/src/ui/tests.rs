use super::*;

#[test]
fn stale_and_duplicate_streams_cannot_rewrite_current_view() {
    let mut ui = Ui {
        rev: 2,
        identity: "active".into(),
        branch: "main".into(),
        ..Default::default()
    };
    let event = |rev: i64, seq: u64, id: &str, branch: &str| json!({"event":"text","session":id,"revision":rev,"branch":branch,"seq":seq,"data":"visible"});
    ui.receive(event(1, 1, "active", "main"));
    ui.receive(event(2, 1, "other", "main"));
    ui.receive(event(2, 1, "active", "fork"));
    assert_eq!(ui.seq, 0);
    ui.receive(event(2, 1, "active", "main"));
    ui.receive(event(2, 1, "active", "main"));
    assert_eq!(ui.seq, 1);
    ui.receive(event(2, 3, "active", "main"));
    assert_eq!(ui.seq, u64::MAX);
    assert!(ui.notice.contains("gap"));
}

#[test]
fn draft_and_modal_cancel_order() {
    let mut ui = Ui {
        running: true,
        ..Default::default()
    };
    ui.insert("水a\u{301}");
    ui.key(KeyEvent::new(K::Backspace, M::NONE)).unwrap();
    assert_eq!(ui.draft, "水");
    ui.key(KeyEvent::new(K::Char('z'), M::CONTROL)).unwrap();
    ui.key(KeyEvent::new(K::Char('p'), M::CONTROL)).unwrap();
    ui.key(KeyEvent::new(K::Esc, M::NONE)).unwrap();
    assert!(!ui.stop);
    assert_eq!(ui.draft, "水a\u{301}");
    ui.key(KeyEvent::new(K::Esc, M::NONE)).unwrap();
    assert!(ui.stop);
    assert!(!ui.panel_result("/mcp", &json!({"confirm":"/run NOT ALLOWED"})));
    assert_eq!(clean("ok\x1b[2J\u{202e}"), "ok[2J");
}

#[test]
fn edit_setting_keeps_chat_draft_and_requires_confirmation() {
    let mut ui = Ui {
        values: Some(control::Values {
            effort: "auto".into(),
            output: 8192,
            settings: Default::default(),
        }),
        config: json!({"seq_ctx":131072}),
        ..Default::default()
    };
    ui.insert("unfinished");
    let mut press = |k| ui.key(KeyEvent::new(k, M::NONE)).unwrap();
    press(K::F(5));
    for _ in 0..9 {
        press(K::Down);
    }
    press(K::Enter);
    for c in "0.5".chars() {
        press(K::Char(c));
    }
    press(K::Enter);
    assert_eq!(ui.draft, "unfinished");
    assert_eq!(
        ui.queue.pop_front().unwrap().text,
        "/engine plan temperature=0.5"
    );
}

#[test]
fn unavailable_settings_never_submit() {
    let mut ui = Ui {
        values: Some(control::Values {
            effort: "auto".into(),
            output: 8192,
            settings: Default::default(),
        }),
        config: json!({"seq_ctx":32768,"estimated":true}),
        ..Default::default()
    };
    ui.insert("draft");
    ui.engine();
    for tab in ["General", "Performance", "Agents", "Context", "Tools"] {
        assert!(ui.panel.contains(tab));
        for index in 0..ui.items.len() {
            if ui.items[index].1.is_empty() {
                ui.selected = index;
                ui.key(KeyEvent::new(K::Enter, M::NONE)).unwrap();
                assert!(ui.panel.contains(tab));
                assert!(ui.queue.is_empty());
            }
        }
        ui.key(KeyEvent::new(K::Right, M::NONE)).unwrap();
    }
    assert!(ui.panel.contains("General"));
    ui.key(KeyEvent::new(K::Left, M::NONE)).unwrap();
    ui.selected = ui
        .items
        .iter()
        .position(|(_, key)| key == "/attach @")
        .unwrap();
    ui.key(KeyEvent::new(K::Enter, M::NONE)).unwrap();
    assert_eq!(ui.draft, "/attach @");
    assert!(ui.queue.is_empty());
    ui.key(KeyEvent::new(K::Char('z'), M::CONTROL)).unwrap();
    assert_eq!(ui.draft, "draft");
}

#[test]
fn dashboard_updates_only_from_observations() {
    let mut ui = Ui {
        w: 100,
        h: 40,
        running: true,
        config: json!({"seqs":1}),
        ..Default::default()
    };
    ui.show_dashboard(dashboard::View::Status(Value::Null));
    assert!(ui.render().contains("Decode - tok/s"));
    assert!(ui.render().contains("MTP accepted  -"));
    ui.show_dashboard(dashboard::View::Swarm);
    assert!(ui.render().contains("P Contract · no events"));
    let event = |seq, kind, data| json!({"branch":"role-1_P","revision":0,"seq":seq,"event":kind,"data":data});
    ui.receive(event(
        1,
        "request",
        json!({"model":"fixture","role":"P","workspace":"base"}),
    ));
    ui.receive(event(2, "text", json!("visible output")));
    ui.receive(event(3, "usage", json!({"output":22,"decode":50})));
    ui.update_dashboard();
    assert!(
        ui.render()
            .contains("P Contract · usage · 22 tokens · 50.0 tok/s")
    );
    ui.selected = ui
        .items
        .iter()
        .position(|(_, key)| key == "/role role-1_P")
        .unwrap();
    ui.w = 26;
    ui.update_dashboard();
    ui.key(KeyEvent::new(K::Enter, M::NONE)).unwrap();
    assert_eq!(ui.panel, "Role details");
    ui.w = 100;
    ui.update_dashboard();
    assert!(ui.render().contains("visible output"));
    assert!(ui.render().contains("Model fixture"));
    assert!(ui.queue.is_empty());
}

#[test]
fn multiline_view_always_includes_insertion_point() {
    let mut ui = Ui {
        w: 12,
        h: 6,
        ..Default::default()
    };
    ui.insert("0123456789\nsecond\nthird\nfourth");
    for i in [0, 9, 10, 11, 17, ui.draft.len()] {
        ui.pos = i;
        for height in [1, 3, 6, 12] {
            ui.h = height;
            let draft = ui.render();
            assert!(draft.contains('▏'));
        }
    }
}

#[test]
fn expanding_an_untrusted_tool_result_never_executes_it() {
    let mut ui = Ui {
        w: 80,
        h: 24,
        ..Default::default()
    };
    ui.tools.push("/quit\n/model".into());
    ui.submit("/tools", false);
    ui.tools.push("another result".into());
    ui.key(KeyEvent::new(K::Enter, M::NONE)).unwrap();
    assert!(ui.render().contains("/model"));
    assert!(!ui.quit && ui.queue.is_empty() && ui.draft.is_empty());
    ui.key(KeyEvent::new(K::Enter, M::NONE)).unwrap();
    assert_eq!(ui.panel, "Tool results");
    assert_eq!(ui.items.len(), 2);
}

#[test]
fn commands_are_never_model_corrections() {
    for line in [
        "/diff",
        "/mcp call demo lookup {\"private\":1}",
        "  /mcp allow demo tool {}",
    ] {
        let mut ui = Ui {
            running: true,
            ..Default::default()
        };
        ui.insert(line);
        ui.key(KeyEvent::new(K::Enter, M::ALT)).unwrap();
        assert_eq!(ui.draft, line);
        assert!(ui.queue.is_empty() && !ui.stop);
        ui.key(KeyEvent::new(K::Enter, M::NONE)).unwrap();
        assert_eq!(ui.queue.front().unwrap().text, line);
        if line.contains("/mcp") {
            assert!(ui.history.is_empty());
        }
    }
    let mut ui = Ui {
        running: true,
        ..Default::default()
    };
    ui.insert("please stop");
    ui.key(KeyEvent::new(K::Enter, M::ALT)).unwrap();
    assert_eq!(
        ui.queue.front().unwrap().text,
        "/run Correction: please stop"
    );
    assert!(ui.stop);
}

#[test]
fn arrow_history_preserves_unsent_text_and_panels_ignore_control_letters() {
    let mut ui = Ui {
        history: ["one".into(), "two".into()].into(),
        ..Default::default()
    };
    ui.insert("unfinished");
    ui.pos = 3;
    for (key, want) in [
        (K::Up, "two"),
        (K::Up, "one"),
        (K::Up, "one"),
        (K::Down, "two"),
        (K::Down, "unfinished"),
    ] {
        ui.key(KeyEvent::new(key, M::NONE)).unwrap();
        assert_eq!(ui.draft, want);
    }
    assert_eq!(ui.pos, 3);
    ui.palette();
    ui.key(KeyEvent::new(K::Char('k'), M::CONTROL)).unwrap();
    assert!(ui.filter.is_empty());
}

#[test]
fn settings_review_survives_a_busy_panel_and_precedes_queued_work() {
    let mut ui = Ui {
        w: 100,
        h: 24,
        running: true,
        ..Default::default()
    };
    ui.enqueue("later", Placement::Back);
    ui.palette();
    let review = json!({"origin":"model","confirm":"/engine confirm exact"});
    ui.finish(
        "/plan try it",
        Ok(json!({"answer":"done","control_review":review})),
    );
    assert_eq!(ui.panel, "Actions");
    ui.key(KeyEvent::new(K::Esc, M::NONE)).unwrap();
    assert_eq!(ui.panel, "Review change");
    assert_eq!(ui.queue.len(), 1);
    ui.key(KeyEvent::new(K::Up, M::NONE)).unwrap();
    ui.key(KeyEvent::new(K::Enter, M::NONE)).unwrap();
    assert_eq!(ui.queue.pop_front().unwrap().text, "/engine confirm exact");
    assert_eq!(ui.queue.pop_front().unwrap().text, "later");
}

mod queue;

#[test]
fn tiny_terminal_measures_displayed_draft() {
    for (ascii, draft, w, cursor) in [(true, "a\u{301}b\u{301}", 6, '|'), (false, "a\tbc", 7, '▏')]
    {
        let mut ui = Ui {
            ascii,
            w,
            h: 2,
            mono: true,
            ..Default::default()
        };
        ui.insert(draft);
        assert!(ui.render().contains(cursor));
        assert_eq!(ui.draft, draft);
    }
}

#[test]
fn prior_check_does_not_finish_an_interrupted_job() {
    let mut ui = Ui {
        w: 100,
        h: 14,
        ..Default::default()
    };
    ui.finish("go",Ok(json!({"answer":"partial","live":{"outcome":"stopped"},"status":{"result":"check passed"}})));
    let view = ui.render();
    assert!(view.contains("Turn incomplete · stopped"));
    assert!(!view.contains("Turn finished"));
}

mod transcript;
