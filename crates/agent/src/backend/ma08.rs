//! Optional operations belong to the currently bound worker.
use super::*;

fn entry(seats: u64) -> Value {
    json!({"id":"fixture","meta":{"chat_protocol":"amd-engine-chat-v1",
        "engine":{"seqs":seats,"seq_ctx":32768,"native_checkpoint":true,
        "h20_side":true,"isolated_swarm":true,"mmproj":true,
        "identity":{"projector":{"sha256":"a"}}}}})
}

#[tokio::test]
async fn ma08_local_operations_require_a_private_worker_and_matching_seats() -> Result<()> {
    for n in [1, 2] {
        for native in [true, false] {
            let b = if native {
                Backend::native(axum::Router::new())
            } else {
                Backend::http(1)
            };
            let c = b.adapter.inspect(&b.transport, entry(n)).await?;
            assert_eq!(c["isolated_swarm"], native && n == 2);
            assert_eq!(c["h20_side"], n == 1);
            assert_eq!(c["native_checkpoint"], native && n == 1);
            assert_eq!(b.draft_benefit(&c, 512)?, native && n == 1);
            assert!(!b.draft_benefit(&c, 1)?);
            for (field, allowed) in [
                ("native_checkpoint", native && n == 1),
                ("swarm_pair", native && n == 2),
                ("h20_side", n == 1),
            ] {
                assert_eq!(b.prepare(&json!({(field):true})).is_ok(), allowed);
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn m24_changed_projector_requires_fresh_binding() -> Result<()> {
    let b = Backend::http(2);
    let mut m = entry(1);
    let original = b.adapter.inspect(&b.transport, m.clone()).await?;
    m["meta"]["engine"]["identity"]["projector"]["sha256"] = json!("b");
    assert!(b.adapter.inspect(&b.transport, m.clone()).await.is_err());
    assert!(b.prepare(&json!({})).is_err());
    let new = Backend::http(2);
    let next = new.adapter.inspect(&new.transport, m).await?;
    assert_ne!(original["fingerprint"], next["fingerprint"]);
    assert!(new.plan(&original, 1, false).is_err());
    Ok(())
}

#[tokio::test]
async fn m34_draft_cost_and_epoch_checked_even_when_ids_match() -> Result<()> {
    let b = Backend::native(axum::Router::new());
    let mut m = entry(1);
    let c = b.adapter.inspect(&b.transport, m.clone()).await?;
    let exp = experiments::Experiments {
        expected: Some((c["fingerprint"].as_str().unwrap().into(), vec![1, 2])),
        ..Default::default()
    };
    let mut req = json!({});
    assert!(!exp.discard_mismatch(&mut req, &[1, 2], &c));
    m["meta"]["engine"]["worker_epoch"] = json!(2);
    let next = b.adapter.inspect(&b.transport, m).await?;
    assert!(!b.draft_benefit(&c, 512)?);
    assert!(exp.discard_mismatch(&mut req, &[1, 2], &next));
    assert_eq!(req["cache_prompt"], false);
    b.observe(&next, &Reply::default(), Duration::ZERO, false);
    assert!(!b.draft_benefit(&next, 500)?);
    Ok(())
}

#[tokio::test]
async fn ma08_schema_delta_uses_each_rendered_template() -> Result<()> {
    let mut counts = vec![];
    let tool = tools::Policy::default()
        .schemas_for(&session::State::default())
        .remove(0);
    for f in [Format::Bytes, Format::Scalars] {
        let b = Session::new(Transport::Replay([].into()), Registry::fixed(f));
        let mut req = json!({"messages":[{"role":"user","content":"prüfe"}],"tools":[]});
        let plain = b.tokens(&req).await?.len();
        req["tools"] = json!([tool]);
        let delta = b.tokens(&req).await?.len().checked_sub(plain).unwrap();
        assert!(delta > 0);
        counts.push(delta);
    }
    assert_ne!(counts[0], counts[1]);
    Ok(())
}
