//! Q-T04. Exercise the input paths, including a different capacity in this fixture only.
use super::*;

const TEXT: &str = "Grüße 水á";
const PRIVATE: &str = "  /mcp call example lookup {\"private\":1}";

fn queued(ui: &Ui) -> VecDeque<String> {
    ui.queue.iter().map(|q| q.text.clone()).collect()
}

fn cases(mut test: impl FnMut(Ui, bool)) {
    for (limit, override_limit) in [(32, None), (3, Some(3))] {
        for count in [0, limit - 1, limit] {
            let mut ui = Ui {
                w: 100,
                h: 24,
                running: true,
                queue_limit: override_limit,
                ..Default::default()
            };
            for i in 0..count {
                ui.enqueue(&format!("item-{i}"), Placement::Back);
            }
            ui.insert(TEXT);
            ui.pos = 1;
            test(ui, count < limit);
        }
    }
}

fn press(ui: &mut Ui, key: K) {
    ui.key(KeyEvent::new(key, M::NONE)).unwrap();
}

fn palette(ui: &mut Ui, action: &str) {
    ui.key(KeyEvent::new(K::Char('p'), M::CONTROL)).unwrap();
    ui.selected = ui.items.iter().position(|(_, key)| key == action).unwrap();
    press(ui, K::Enter);
}

fn draft(ui: &Ui) {
    assert_eq!(ui.draft, TEXT);
    assert_eq!(ui.pos, 1);
    assert_eq!(ui.undo.len(), 1);
    assert!(ui.history.is_empty());
}

#[test]
fn only_admitted_text_consumes_a_draft_or_stops_the_turn() {
    for key in ["enter", "alt", "palette"] {
        cases(|mut ui, room| {
            let mut expected = queued(&ui);
            match key {
                "enter" => press(&mut ui, K::Enter),
                "alt" => ui.key(KeyEvent::new(K::Enter, M::ALT)).unwrap(),
                _ => palette(&mut ui, "/correct-now"),
            }
            if room {
                if key == "enter" {
                    expected.push_back(TEXT.into());
                } else {
                    expected.push_front(format!("/run Correction: {TEXT}"));
                }
                assert!(ui.draft.is_empty() && ui.undo.is_empty());
                assert_eq!(ui.history, [TEXT]);
            } else {
                draft(&ui);
                assert!(ui.notice.contains("Queue full"));
            }
            assert_eq!(ui.stop, room && key != "enter");
            assert_eq!(queued(&ui), expected);
        });
    }
}

#[test]
fn all_queued_commands_observe_the_same_limit() {
    for command in [
        "/queue more",
        "/queueing",
        "/context results",
        "/swarm task",
        "/run work",
        PRIVATE,
    ] {
        cases(|mut ui, room| {
            let mut expected = queued(&ui);
            ui.replace(command.into());
            press(&mut ui, K::Enter);
            if room {
                expected.push_back(command.into());
                assert!(ui.draft.is_empty());
            } else {
                assert_eq!(ui.draft, command);
            }
            assert_eq!(ui.history.is_empty(), !room || command == PRIVATE);
            assert_eq!(queued(&ui), expected);
            assert!(ui.panel.is_empty() && !ui.stop);
        });
    }
    for (key, command) in [
        (Some(2), "/sessions"),
        (Some(6), "/skills"),
        (None, "/diff"),
    ] {
        cases(|mut ui, room| {
            let mut expected = queued(&ui);
            if let Some(n) = key {
                press(&mut ui, K::F(n));
            } else {
                palette(&mut ui, command);
            }
            if room {
                expected.push_back(command.into());
            }
            assert_eq!(queued(&ui), expected);
            draft(&ui);
        });
    }
}

#[test]
fn local_actions_leave_draft_and_order_alone() {
    cases(|mut ui, _| {
        let expected = queued(&ui);
        ui.answer = "answer".into();
        for action in [
            "/queue", "/history", "/copy", "/context", "/swarm", "/tools",
        ] {
            palette(&mut ui, action);
            assert!(!ui.panel.is_empty(), "{action}");
            press(&mut ui, K::Esc);
            draft(&ui);
            assert_eq!(queued(&ui), expected);
            assert!(!ui.stop);
        }
        palette(&mut ui, "/queue");
        if !expected.is_empty() {
            press(&mut ui, K::Enter);
            assert_eq!(ui.draft, "item-0");
            assert_eq!(ui.queue.len(), expected.len() - 1);
            ui.key(KeyEvent::new(K::Char('z'), M::CONTROL)).unwrap();
            assert_eq!(ui.draft, TEXT);
            assert_eq!(ui.pos, 1);
        }
    });
}

#[test]
fn numeric_preview_retains_a_refused_value() {
    cases(|mut ui, room| {
        let mut expected = queued(&ui);
        ui.open("Set temperature", vec![]);
        press(&mut ui, K::Char('1'));
        press(&mut ui, K::Enter);
        if room {
            expected.push_back("/engine plan temperature=1".into());
            assert!(ui.number.is_empty() && ui.panel.is_empty());
        } else {
            assert_eq!(ui.number, "1");
            assert_eq!(ui.panel, "Set temperature");
        }
        draft(&ui);
        assert_eq!(queued(&ui), expected);
    });
}

#[test]
fn review_needs_room_and_a_fresh_confirmation_after_edit() {
    cases(|mut ui, room| {
        let mut expected = queued(&ui);
        let review = json!({"confirm":"/engine confirm exact","change":"original"});
        ui.finish("/engine plan", Ok(review.clone()));
        assert_eq!(ui.panel, "Review change");
        press(&mut ui, K::Up);
        press(&mut ui, K::Enter);
        if !room {
            assert!(ui.panel.starts_with("Queue"));
            assert_eq!(queued(&ui), expected);
            press(&mut ui, K::Delete);
            expected.pop_front();
            press(&mut ui, K::Esc);
            assert_eq!(ui.panel, "Review change");
            assert_eq!(ui.pending_review.as_ref(), Some(&review));
            assert_eq!(queued(&ui), expected);
            press(&mut ui, K::Up);
            press(&mut ui, K::Enter);
        }
        expected.push_front("/engine confirm exact".into());
        assert_eq!(queued(&ui), expected);
        assert!(ui.pending_review.is_none() && ui.panel.is_empty());
        draft(&ui);
    });
}

#[test]
fn live_controls_and_live_work_at_capacity() {
    cases(|mut ui, room| {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        ui.live_input = Some(tx);
        let expected = queued(&ui);
        for line in ["/queue separate", "/append next", "/before 1 test"] {
            assert_eq!(ui.submit(line, false), room);
            if room {
                assert_eq!(rx.try_recv().unwrap().unwrap(), line);
            } else {
                assert!(rx.try_recv().is_err());
            }
        }
        for line in ["/btw why?", "/steer change", "/status"] {
            assert!(ui.submit(line, false));
            assert_eq!(rx.try_recv().unwrap().unwrap(), line);
        }
        assert!(ui.submit("/status", false));
        // A full live inbox refuses input independently of the waiting list.
        ui.key(KeyEvent::new(K::Enter, M::ALT)).unwrap();
        draft(&ui);
        assert!(!ui.stop);
        assert!(!ui.submit("/stop", false));
        assert_eq!(queued(&ui), expected);
        assert_eq!(rx.try_recv().unwrap().unwrap(), "/status");
        assert!(ui.submit("/stop", false));
        assert_eq!(rx.try_recv().unwrap().unwrap(), "/stop");
        assert!(ui.queue.is_empty());
        draft(&ui);
    });
}

#[test]
fn finishing_a_preview_does_not_replace_the_open_queue() {
    cases(|mut ui, _| {
        let expected = queued(&ui);
        palette(&mut ui, "/queue");
        ui.finish("/undo", Ok(json!({"confirm":"/undo exact"})));
        assert!(ui.panel.starts_with("Queue"));
        press(&mut ui, K::Esc);
        assert_eq!(ui.panel, "Review change");
        press(&mut ui, K::Esc);
        assert!(ui.panel.is_empty() && ui.pending_review.is_none());
        assert_eq!(queued(&ui), expected);
        draft(&ui);
    });
}

#[test]
fn private_entries_stay_out_of_history_and_a_live_stop_removes_stale_rows() {
    let mut ui = Ui {
        running: true,
        w: 100,
        h: 24,
        queue_limit: Some(1),
        ..Default::default()
    };
    ui.insert(PRIVATE);
    press(&mut ui, K::Enter);
    palette(&mut ui, "/queue");
    assert!(!ui.render().contains("private"));
    press(&mut ui, K::Enter);
    assert_eq!(ui.draft, PRIVATE);
    press(&mut ui, K::Enter);
    assert!(ui.history.is_empty());
    palette(&mut ui, "/queue");
    ui.clear_queue();
    press(&mut ui, K::Enter);
    assert!(ui.items.is_empty() && ui.draft.is_empty());
}
