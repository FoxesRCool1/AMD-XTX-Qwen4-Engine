use super::*;

fn ui() -> Ui {
    Ui {
        w: 116,
        h: 32,
        running: true,
        truecolor: true,
        ..Default::default()
    }
}

fn event(ui: &mut Ui, kind: &str, data: Value) {
    ui.receive(json!({"event":kind,"seq":ui.seq+1,"revision":0,"data":data}));
}

#[test]
fn task_queue_and_draft_survive_every_frame() {
    let mut ui = ui();
    ui.begin("create project");
    event(&mut ui, "text", json!("```js\n"));
    for i in 1..=500 {
        event(&mut ui, "text", json!(format!("// tile {i}\n")));
        if i == 50 {
            ui.insert("which genre?");
            ui.send(false);
            ui.insert("faster opponents");
            ui.pos = 6;
        }
        let view = ui.render();
        assert_eq!(view.matches("create project").count(), 1);
        assert!(view.contains(&format!("tile {i}")));
        if i >= 50 {
            assert_eq!(view.matches("which genre?").count(), 1);
            assert!(view.contains("WAITING") && view.contains("1 in /queue"));
            assert!(view.contains("faster") && view.contains("▊") && view.contains(" opponents"));
        }
    }
    ui.finish(
        "create project",
        Ok(json!({"answer":"unused","status":{"result":"unverified"}})),
    );
    let view = ui.render();
    assert!(view.contains("create project") && !view.contains("unused"));
    let line = ui.queue.pop_front().unwrap();
    ui.begin(&line.text);
    let view = ui.render();
    assert_eq!(view.matches("which genre?").count(), 1);
    assert!(!view.contains("WAITING"));
    assert_eq!(ui.draft, "faster opponents");
    assert_eq!(ui.pos, 6);
}

#[test]
fn live_ids_separate_receipt_application_and_side_code() {
    let mut ui = ui();
    ui.begin("main task");
    event(&mut ui, "text", json!("``"));
    event(&mut ui, "text", json!("`js\n> x\n# y\n+ z\n- t\n! u"));
    ui.pending.sent("adjust speed");
    assert!(ui.render().contains("SENT"));
    event(
        &mut ui,
        "live",
        json!({"state":"pending","kind":"steer","step":3,"id":5,"receipt":5,"last":5}),
    );
    assert!(ui.render().contains("CORRECTION PENDING"));
    assert_eq!(ui.wait_count(), 0);
    event(&mut ui, "live", json!({"state":"applied","id":5}));
    ui.pending.sent("why?");
    event(
        &mut ui,
        "live",
        json!({"state":"side","id":6,"receipt":6,"last":6}),
    );
    event(&mut ui, "side_text", json!("side only\n```rs\nlet a"));
    event(&mut ui, "tool_start", json!({"name":"list_files"}));
    event(&mut ui, "tool_end", json!({"name":"list_files"}));
    event(&mut ui, "text", json!("return 42;\n```\n**done**"));
    let lines = &ui.log.lines;
    assert_eq!(lines.iter().filter(|l| l.role.user()).count(), 3);
    for line in lines.iter().filter(|l| {
        matches!(
            l.text.as_str(),
            "> x" | "# y" | "+ z" | "- t" | "! u" | "return 42;"
        )
    }) {
        assert_eq!(line.language.as_deref(), Some("js"));
        assert_eq!(line.role, Role::Assistant);
    }
    assert!(
        lines
            .iter()
            .any(|l| l.text == "let a" && l.language.as_deref() == Some("rs"))
    );
    assert!(lines.back().unwrap().language.is_none());
    assert_eq!(ui.render().matches("adjust speed").count(), 1);
    event(&mut ui, "text", json!("\nlong".repeat(80)));
    let view = ui.render();
    assert!(view.contains("main task") && view.contains("adjust speed"));
    assert!(!view.contains("why?"));
}

#[test]
fn equal_inputs_are_distinct_and_waiting_tracks_identity() {
    let mut ui = ui();
    for s in ["one", "same", "same", "latest"] {
        ui.enqueue(s, Placement::Back);
    }
    ui.open_queue();
    ui.selected = 3;
    let key = |ui: &mut Ui, k| ui.key(KeyEvent::new(k, M::NONE)).unwrap();
    key(&mut ui, K::Left);
    assert!(ui.waiting().unwrap().contains("latest"));
    key(&mut ui, K::Delete);
    assert!(ui.waiting().unwrap().contains("same"));
    key(&mut ui, K::Enter);
    assert_eq!(ui.draft, "same");
    assert_eq!(ui.wait_count(), 2);
    ui.clear_queue();
    ui.pending.sent("same");
    ui.pending.sent("same");
    for id in [1, 2] {
        event(
            &mut ui,
            "live",
            json!({"id":id,"receipt":id,"last":id,"state":"pending","kind":"queue","step":id}),
        );
    }
    assert_eq!(ui.wait_count(), 2);
    ui.pending.sent("/withdraw 1");
    event(
        &mut ui,
        "live",
        json!({"id":3,"receipt":3,"last":3,"state":"cancelled"}),
    );
    assert_eq!(ui.wait_count(), 1);
    event(&mut ui, "live", json!({"id":2,"state":"started"}));
    assert_eq!(ui.wait_count(), 0);
    ui.pending.sent("rejected");
    event(
        &mut ui,
        "live",
        json!({"id":4,"receipt":4,"last":4,"state":"refused"}),
    );
    assert_eq!(ui.draft, "same");
    key(&mut ui, K::Up);
    assert_eq!(ui.draft, "rejected");
    key(&mut ui, K::Down);
    assert_eq!(ui.draft, "same");
}

#[test]
fn resize_preserves_read_position() {
    let mut ui = ui();
    ui.begin("task");
    ui.log.delta(Role::Assistant, "1234水ab5678");
    ui.log.scroll(-1, 6, false);
    assert_eq!(ui.log.view(6, 1, false)[0].text, "水ab");
    ui.log.delta(Role::Assistant, "more");
    assert_eq!(ui.log.view(10, 1, false)[0].text, "1234水ab");
    ui.log.scroll(isize::MAX, 8, false);
    for i in 0..100 {
        ui.log.delta(Role::Assistant, &format!("\nrow {i}"));
    }
    ui.key(KeyEvent::new(K::PageUp, M::NONE)).unwrap();
    let anchor = ui.log.anchor;
    for _ in 0..200 {
        ui.log.delta(Role::Assistant, "\nnew");
    }
    ui.enqueue("queued", Placement::Back);
    ui.insert("draft");
    for (w, h) in [(160, 48), (80, 24), (40, 12)] {
        ui.w = w;
        ui.h = h;
        let view = ui.render();
        assert_eq!(ui.log.anchor, anchor);
        assert!(view.contains("row 91") && !view.contains("task"));
        assert!(view.contains("WAITING") && view.contains("draft"));
        assert!(view.contains(if ui.styled() { "▊" } else { "▏" }));
    }
    ui.key(KeyEvent::new(K::End, M::NONE)).unwrap();
    assert!(ui.render().contains("task") && ui.render().contains("new"));
}

#[test]
fn bounded_history_safe_glyphs_and_small_windows() {
    let mut ui = ui();
    ui.begin(&format!("TASK {}", "👩‍💻水a\u{301}".repeat(500)));
    ui.log.delta(Role::Assistant, &"x\n".repeat(20001));
    assert_eq!(ui.log.lines.len(), 20000);
    ui.log.delta(Role::Assistant, &"Z".repeat((8 << 20) + 1));
    assert!(ui.log.lines.iter().map(|l| l.text.len()).sum::<usize>() <= 8 << 20);
    ui.enqueue("next", Placement::Back);
    ui.insert("ö水");
    for ascii in [true, false] {
        ui.ascii = ascii;
        ui.mono = true;
        for (w, h) in [(40, 12), (30, 3), (15, 2), (4, 1), (0, 0)] {
            ui.w = w;
            ui.h = h;
            let view = ui.render();
            assert!(view.contains(if ascii { '|' } else { '▏' }));
            assert_eq!(view.matches("\x1b[2K").count(), h.max(1));
            if ascii {
                assert!(view.is_ascii())
            }
            if h >= 3 {
                assert!(view.contains("TASK") && view.contains("next"))
            }
        }
    }
}

#[test]
fn reload_uses_roles_and_never_renders_private_arguments() {
    let mut ui = ui();
    let private = "/mcp call example lookup SECRET";
    let saved = [
        json!({"role":"user","content":private}),
        json!({"role":"assistant","content":"> literal\n```js\n! expr\n```\n\u{1b}]52;bad\u{7}"}),
    ];
    ui.restore_messages(saved.iter());
    ui.enqueue(private, Placement::Back);
    ui.finish(private, Err(anyhow::anyhow!("SECRET")));
    ui.finish(private, Ok(json!({"untrusted_text":"SECRET"})));
    let out = ui.render();
    assert!(!out.contains("SECRET") && !out.contains("\x1b]"));
    assert!(out.contains("> literal") && out.contains("! expr"));
    assert_eq!(ui.log.lines.iter().filter(|l| l.role.user()).count(), 1);
}

#[test]
fn partial_task_is_replaced_once_and_new_request_resets_code() {
    let mut ui = ui();
    ui.w = 40;
    ui.h = 12;
    ui.begin("first line\nsecond\nthird");
    let rows = ui.log.view(39, 7, false);
    assert_eq!(rows.iter().filter(|r| r.role == Role::User).count(), 3);
    event(&mut ui, "text", json!("```js\n1\n2\n3\n4\n5"));
    let view = ui.render();
    assert!(view.contains("first line…") && !view.contains("second"));
    event(&mut ui, "request", json!({}));
    event(&mut ui, "text", json!("retry"));
    assert!(ui.log.lines.back().unwrap().language.is_none());
    ui.finish("retry", Ok(json!({"answer":"retry"})));
    assert_eq!(ui.render().matches("retry").count(), 1);
}

#[test]
fn rich_history_expands_old_code_and_preserves_input() {
    let mut ui = ui();
    ui.h = 46;
    ui.begin("create project");
    ui.log.delta(Role::Assistant, "```js\n");
    for i in 1..=100 {
        ui.log
            .delta(Role::Assistant, &format!("const item = {i};\n"));
    }
    ui.log.delta(Role::Assistant, "```");
    ui.begin("next");
    ui.insert("text \u{e000} ▊\n> x");
    let view = ui.render();
    assert!(view.contains("100 lines") && view.contains("PgUp to expand"));
    assert!(view.contains("create project") && view.contains("next"));
    assert!(view.contains("text \u{e000} ▊") && view.contains("> x"));
    ui.key(KeyEvent::new(K::PageUp, M::NONE)).unwrap();
    let view = ui.render();
    assert!(!view.contains("PgUp to expand"));
    assert!(view.contains("   89  "));
    ui.key(KeyEvent::new(K::End, M::NONE)).unwrap();
    assert!(ui.render().contains("PgUp to expand"));
}

#[test]
fn truecolor_frame_fits_with_wide_text_and_an_offline_engine() {
    let mut ui = ui();
    ui.running = false;
    ui.session = "test".into();
    ui.path = "水".repeat(160);
    ui.log.welcome(&[]);
    ui.log.failure(
        "/engine refresh",
        &anyhow::anyhow!("Cannot connect to 127.0.0.1:8090"),
    );
    let view = ui.render();
    assert!(view.contains("◆ CRIMSON") && view.contains("Disconnected"));
    assert!(view.contains("Cannot connect") && !view.contains("Ready"));
    ui.config = json!({"model_id":"fixture","seq_ctx":131072});
    assert!(!ui.render().contains("Cannot connect"));
    ui.begin(&"水".repeat(350));
    ui.insert(&"a\u{301}水".repeat(150));
    ui.enqueue(&"x".repeat(300), Placement::Back);
    let ansi = regex::Regex::new(r"\x1b\[[0-9;]*[mK]").unwrap();
    let positions = regex::Regex::new(r"\x1b\[[0-9]+;1H").unwrap();
    for (w, h) in [(72, 18), (80, 24), (116, 32), (160, 50)] {
        ui.w = w;
        ui.h = h;
        let view = ui.render();
        assert!(view.contains("1 in /queue"));
        assert_eq!(positions.find_iter(&view).count(), h);
        for line in positions.split(&view).skip(1) {
            let text = ansi.replace_all(line, "");
            assert!(text.width() < w, "{text}");
        }
    }
}
