use super::*;

fn prompt(id: usize) -> PromptProgress {
    PromptProgress {
        total: 40 + id,
        processed: 20 + id,
        cache: id,
        ..Default::default()
    }
}

fn check(slots: &Slots, tasks: &[u64], queued: usize) {
    let v = slots.snapshot(4096);
    let rows = v.as_array().unwrap();
    let active = tasks.iter().filter(|&&id| id != 0).count();
    assert_eq!(rows.len(), tasks.len());
    assert_eq!(slots.pending(), active + queued);
    for (i, (&task, row)) in tasks.iter().zip(rows).enumerate() {
        let p = if task == 0 {
            PromptProgress::default()
        } else {
            prompt(task as usize)
        };
        assert_eq!(
            *row,
            json!({
                "id":i, "is_processing":task != 0, "id_task":task, "n_ctx":4096,
                "decode_width":0,"is_decoding":false,
                "capacity":tasks.len(), "active":active, "queued":queued, "pending":active + queued,
                "n_prompt_tokens":p.total, "n_prompt_tokens_cache":p.cache,
                "n_prompt_tokens_processed":p.processed, "next_token":[{"n_decoded":2 * task}]
            })
        );
    }
}

#[test]
fn occupancy_comes_from_assignments_even_during_load() {
    for (tasks, waiting) in [
        (&[0][..], 0),
        (&[1], 2),
        (&[0, 0], 2),
        (&[0, 1], 0),
        (&[1, 2], 3),
        (&[2, 0, 1], 0),
        (&[3, 1, 5, 4, 2], 2),
    ] {
        let slots = Slots::new(tasks.len());
        let idle = vec![0; tasks.len()];
        check(&slots, &idle, 0);
        let count = waiting + tasks.iter().filter(|&&id| id != 0).count();
        for id in 1..=count as u64 {
            slots.queue(id);
        }
        check(&slots, &idle, count);
        for (seat, &id) in tasks.iter().enumerate().rev().filter(|&(_, &id)| id != 0) {
            slots.assign(id, seat, prompt(id as usize));
            slots.tokens(id, id as usize * 2);
        }
        check(&slots, tasks, waiting);
        for id in (1..=count as u64).rev() {
            slots.finish(id);
        }
        check(&slots, &idle, 0);
    }
}

#[test]
fn cancelled_and_stale_callbacks_cannot_touch_a_reused_seat() {
    let s = Slots::new(2);
    for id in 1..=4 {
        s.queue(id);
    }
    s.finish(1); // cancelled in the queue
    s.assign(1, 0, prompt(1));
    for (id, seat) in [(2, 1), (3, 0)] {
        s.assign(id, seat, prompt(id as usize));
        s.tokens(id, id as usize * 2);
    }
    check(&s, &[3, 2], 1);
    s.finish(3); // decode cancellation
    check(&s, &[0, 2], 1);
    s.assign(4, 0, prompt(4));
    s.tokens(4, 8);
    for id in [1, 3] {
        s.assign(id, 0, prompt(99));
        s.progress(id, prompt(99));
        s.tokens(id, 99);
        s.finish(id);
    }
    check(&s, &[4, 2], 0);
    s.finish(2);
    s.finish(4);
    check(&s, &[0, 0], 0);
}

#[test]
fn polling_sees_one_consistent_generation() {
    use std::sync::Barrier;
    let s = Slots::new(5);
    let ready = Barrier::new(3);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                for _ in 0..200 {
                    ready.wait();
                    let v = s.snapshot(4096);
                    let rows = v.as_array().unwrap();
                    let active = rows.iter().filter(|r| r["is_processing"] == true).count();
                    for (i, row) in rows.iter().enumerate() {
                        assert_eq!(row["id"], i);
                        assert_eq!(row["capacity"], 5);
                        assert_eq!(row["active"], active);
                        assert_eq!(
                            row["pending"],
                            active as u64 + row["queued"].as_u64().unwrap()
                        );
                        assert_eq!(row["pending"], rows[0]["pending"]);
                        assert_eq!(row["id_task"], row["n_prompt_tokens_cache"]);
                    }
                    ready.wait();
                }
            });
        }
        for task in 1..=200 {
            s.queue(task);
            ready.wait();
            s.assign(task, task as usize % 5, prompt(task as usize));
            s.tokens(task, 1);
            s.finish(task);
            ready.wait();
        }
    });
    check(&s, &[0; 5], 0);
}

#[test]
fn decoding_is_distinct_from_occupancy_and_follows_the_generation() {
    let slots = Slots::new(5);
    for id in 1..=7 {
        slots.queue(id);
        if id <= 5 {
            slots.assign(id, id as usize - 1, prompt(id as usize));
        }
    }
    slots.decoding(1, &[0, 4]);
    for (i, row) in slots.snapshot(32768).as_array().unwrap().iter().enumerate() {
        assert_eq!(row["capacity"], 5);
        assert_eq!(row["active"], 5);
        assert_eq!(row["queued"], 2);
        assert_eq!(row["pending"], 7);
        assert_eq!(row["decode_width"], 2);
        assert_eq!(row["is_decoding"], i == 0 || i == 4);
    }
    slots.finish(1);
    slots.assign(6, 0, prompt(6));
    slots.decoding(6, &[0, 2]);
    slots.decoding(1, &[]);
    let v = slots.snapshot(32768);
    assert_eq!(v[0]["id_task"], 6);
    assert_eq!(v[0]["decode_width"], 2);
    assert_eq!(v[4]["is_decoding"], false);
}
