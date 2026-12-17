use super::*;

#[test]
fn event_replay_never_retargets_or_authorizes_another_revision() {
    let mut p = Plan::default();
    p.add(0, Intent::Queue, "main", vec![]).unwrap();
    p.add(1, Intent::Append, "publish", vec![0]).unwrap();
    p.before(2, 1, "test").unwrap();
    let prior = json!(p);
    assert_eq!(p.add(1, Intent::Append, "publish", vec![0]).unwrap(), 1);
    assert!(p.add(1, Intent::Queue, "publish", vec![]).is_err());
    assert!(p.add(1, Intent::Append, "publish", vec![3]).is_err());
    assert!(p.add(1, Intent::Append, "different", vec![0]).is_err());
    assert_eq!(prior, json!(p));
    for step in &mut p.steps {
        step.phase = Phase::Completed;
    }
    let later = p.add(3, Intent::Append, "later", vec![1]).unwrap();
    assert_eq!(p.add(4, Intent::Append, "publish", vec![later]).unwrap(), 4);
    assert!(p.reserve(4).is_err());
}

#[test]
fn repeated_insert_cannot_rewire_another_target() {
    let mut p = Plan::default();
    p.add(0, Intent::Queue, "main", vec![]).unwrap();
    p.add(1, Intent::Append, "first", vec![0]).unwrap();
    p.add(2, Intent::Append, "second", vec![0]).unwrap();
    let check = p.before(3, 1, "check").unwrap();
    let before = json!(p);
    assert_eq!(p.before(3, 1, "check").unwrap(), check);
    assert!(p.before(3, 2, "check").is_err());
    assert!(p.before(3, 1, "different").is_err());
    assert_eq!(json!(p), before);
}

fn journal(db: Connection) -> Journal {
    Journal {
        db,
        job: 1,
        plan: Default::default(),
        switch: Default::default(),
        snapshot: Default::default(),
        pins: Default::default(),
        floor: 0,
        has_check: true,
        active: Default::default(),
        branch: "main".into(),
        session: "test".into(),
        #[cfg(feature = "h20-demo")]
        demo: None,
    }
}

#[test]
fn receipt_replay_after_reopen_reserves_once() {
    let dir = std::env::temp_dir().join(format!("receipt-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("history.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE live_plan(job,revision,body,PRIMARY KEY(job,revision))")
        .unwrap();
    let j = journal(db);
    j.enqueue(0, Intent::Queue, "main").unwrap();
    j.write(|p| p.reserve(0)).unwrap();
    let step = j.enqueue(17, Intent::Append, "check").unwrap();
    drop(j);

    // Reconnect at the durable receipt, before a result or any dispatch of step 1.
    let j = journal(Connection::open(&path).unwrap());
    let saved: String =
        j.db.query_row(
            "SELECT body FROM live_plan WHERE job=1 ORDER BY revision DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    j.plan.replace(serde_json::from_str(&saved).unwrap());
    assert_eq!(j.enqueue(17, Intent::Append, "check").unwrap(), step);
    assert!(j.enqueue(17, Intent::Append, "publish").is_err());
    assert!(j.enqueue(17, Intent::Queue, "check").is_err());
    assert!(j.next().unwrap().is_none());
    j.complete(Phase::Completed, 91).unwrap();
    assert_eq!(j.next().unwrap(), Some((step, "check".into())));
    j.complete(Phase::Completed, 92).unwrap();
    assert!(j.next().unwrap().is_none());
    assert_eq!(j.plan.borrow().steps.len(), 2);
    drop(j);
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn invalid_changes_leave_the_journal_and_reservations_intact() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE live_plan(job,revision,body,PRIMARY KEY(job,revision))")
        .unwrap();
    let j = journal(db);
    j.enqueue(0, Intent::Queue, "main").unwrap();
    j.enqueue(1, Intent::Append, "dependent").unwrap();
    let original = json!(*j.plan.borrow());
    for bad in [vec![0], vec![1], vec![2]] {
        let err = j
            .write(|p| {
                p.steps[0].after = bad;
                p.steps[1].instruction = "must not survive".into();
                Ok(())
            })
            .unwrap_err();
        assert!(err.to_string().contains("invalid plan edge"));
        assert_eq!(json!(*j.plan.borrow()), original);
    }
    let (revision, saved): (i64, String) =
        j.db.query_row(
            "SELECT revision, body FROM live_plan ORDER BY revision DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(revision, 2);
    assert_eq!(serde_json::from_str::<Value>(&saved).unwrap(), original);
    assert!(j.write(|p| p.reserve(1)).is_err());
    j.write(|p| p.reserve(0)).unwrap();
    assert!(j.write(|p| p.reserve(0)).is_err());
}
#[test]
fn reservations_and_restarts() {
    let mut seed = 0x203711_u64;
    for turn in 0..100 {
        let mut p = Plan::default();
        let mut expected = vec![];
        for id in 0..100 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let deps = if id > 0 && !seed.is_multiple_of(3) {
                vec![(seed as usize >> 16) % id]
            } else {
                vec![]
            };
            let ready = deps.iter().all(|&d| expected[d] == Phase::Completed);
            p.add(id as u64, Intent::Append, &format!("test {id}"), deps)
                .unwrap();
            assert!(p.valid());
            assert_eq!(
                p.reserve(id).is_ok(),
                ready,
                "seed 0x203711 turn {turn} step {id}"
            );
            assert!(p.reserve(id).is_err());
            let phase = if !ready {
                Phase::Pending
            } else if seed & 4 == 0 {
                Phase::Completed
            } else {
                Phase::Failed
            };
            p.steps[id].phase = phase;
            expected.push(phase);
            if seed.is_multiple_of(7) {
                p = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
            }
            assert_eq!(p.steps.len(), p.seen.len());
        }
        p.steps[0].after = vec![0];
        assert!(!p.valid());
        p.steps[0].after = vec![101];
        assert!(!p.valid());
        p.steps[0].after = vec![1];
        p.steps[1].after = vec![0];
        assert!(!p.valid());
    }
}

#[test]
fn inserted_failure_blocks_descendants_but_preserves_queue() {
    for outcome in [
        Phase::Failed,
        Phase::Unknown,
        Phase::Cancelled,
        Phase::Completed,
    ] {
        let mut p = Plan::default();
        p.add(0, Intent::Queue, "main", vec![]).unwrap();
        p.add(1, Intent::Append, "publish", vec![0]).unwrap();
        p.add(2, Intent::Append, "release", vec![1]).unwrap();
        p.add(3, Intent::Queue, "independent", vec![]).unwrap();
        let test = p.before(4, 1, "test").unwrap();
        assert_eq!(p.steps[1].after, [0, test]);
        assert!(p.valid());
        assert!(p.reserve(test).is_err());
        p.steps[0].phase = Phase::Completed;
        assert!(p.reserve(1).is_err());
        p.reserve(test).unwrap();
        p.steps[test].phase = outcome;
        p.propagate();
        assert_eq!(p.reserve(1).is_ok(), outcome == Phase::Completed);
        if outcome != Phase::Completed {
            assert_eq!(p.steps[2].phase, Phase::Blocked);
        }
        p.reserve(3).unwrap();
    }
}

#[tokio::test]
async fn delayed_decisions_stay_on_the_job_and_cannot_overtake_a_withdrawal() {
    use super::super::Driver;
    use tokio::sync::oneshot;
    for action in ["append", "withdraw", "stop"] {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE live_plan(job,revision,body,PRIMARY KEY(job,revision))")
            .unwrap();
        let j = Rc::new(Journal {
            job: 89,
            ..journal(db)
        });
        j.enqueue(0, Intent::Queue, "main").unwrap();
        j.write(|p| p.reserve(0)).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "delivery-{}-{action}-{}",
            std::process::id(),
            stamp()
        ));
        fs::create_dir(&dir).unwrap();
        let mut driver = Driver {
            j: j.clone(),
            cancel: dir.join("cancel"),
            backend: Backend::http(0),
            mode: Mode::Rules,
            number: 0,
            start: Instant::now(),
            queue: VecDeque::new(),
            thread: Default::default(),
            timeout: Duration::from_secs(2),
        };
        let (tx, mut input) = mpsc::channel(8);
        let (finish, last) = oneshot::channel();
        let main = async {
            last.await.unwrap();
            j.complete(
                if j.stopped() {
                    Phase::Cancelled
                } else {
                    Phase::Completed
                },
                91,
            )?;
            let next = j.next()?;
            Ok(json!(next.map(|(i, _)| i)))
        };
        let (issued, mut decisions) = mpsc::unbounded_channel();
        let run = driver.drive(&mut input, main, |message| {
            let (send, receive) = oneshot::channel::<()>();
            issued.send((message, send)).unwrap();
            Box::pin(async { receive.await.unwrap() })
        });
        let finish_order = async {
            tx.send(Ok("/append Only on the original job".into()))
                .await
                .unwrap();
            let (first, mut release) = decisions.recv().await.unwrap();
            if action == "withdraw" {
                tx.send(Ok("/withdraw 1".into())).await.unwrap();
                let (second, resolved) = decisions.recv().await.unwrap();
                assert_eq!((first, second), (1, 2));
                assert!(resolved.send(()).is_ok());
            }
            // The producer has ended and a newer decision may be ready.
            finish.send(()).unwrap();
            tokio::task::yield_now().await;
            assert_eq!(j.plan.borrow().steps.len(), 1);
            assert_eq!(j.plan.borrow().steps[0].phase, Phase::Started);
            if action == "stop" {
                tx.send(Ok("/stop".into())).await.unwrap();
                release.closed().await;
                assert!(release.send(()).is_err());
            } else {
                assert!(release.send(()).is_ok());
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(run, finish_order)
        })
        .await
        .unwrap();
        if action == "stop" {
            fs::remove_file(dir.join("cancel")).unwrap();
        }
        fs::remove_dir(dir).unwrap();
        let next = result.unwrap();
        let p = j.plan.borrow();
        assert_eq!(p.stopped, action == "stop");
        if action == "stop" {
            assert_eq!(p.steps.len(), 1);
            assert!(next.is_null());
        } else {
            assert_eq!(p.steps[1].message, 1);
            assert_eq!(p.steps[1].after, vec![0]);
            if action == "withdraw" {
                assert!(next.is_null());
                assert_eq!(p.steps[1].phase, Phase::Cancelled);
            } else {
                assert_eq!(next, 1);
                assert_eq!(p.steps[1].phase, Phase::Started);
            }
        }
        let count: i64 =
            j.db.query_row("SELECT count(*) FROM live_plan WHERE job!=89", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0);
    }
}
