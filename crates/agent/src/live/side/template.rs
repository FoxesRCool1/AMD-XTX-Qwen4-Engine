//! Keep only the rendered turn's template inputs between requests. A
//! command can clear a skill or change the tool router before an idle /btw.
use super::*;
use std::sync::Arc;

const TEMPLATE_FIELDS: [&str; 5] = [
    "tools",
    "tool_choice",
    "reasoning_effort",
    "chat_template_kwargs",
    "reasoning",
];

pub(crate) struct Header {
    request: i64,
    turn: u64,
    binding: Value,
    system: Value,
    fields: serde_json::Map<String, Value>,
}

impl Header {
    pub(crate) fn capture(request: i64, req: &Value, config: &Value) -> Option<Arc<Self>> {
        if config["h20_side"] != true {
            return None;
        }
        let fields = TEMPLATE_FIELDS
            .into_iter()
            .filter_map(|key| Some((key.to_owned(), req.get(key)?.clone())))
            .collect();
        Some(Arc::new(Self {
            request,
            turn: req["metadata"]["turn_id"].as_u64()?,
            binding: config["fingerprint"].clone(),
            system: req["messages"][0].clone(),
            fields,
        }))
    }
}

#[derive(Clone)]
pub(super) struct Setup {
    settings: crate::control::Settings,
    handles: bool,
    skill: Option<String>,
    previous: Option<Arc<Header>>,
}

impl Snapshot {
    pub fn from_state(db: &Store, opt: &Options, config: Value) -> Result<Self> {
        let (id, mut state) = db.settled()?;
        let previous = db
            .side_header
            .clone()
            .filter(|h| h.request <= id && h.turn == state.turn);
        let mut messages = vec![Value::Null];
        messages.extend(state.messages.to_vec());
        state.anchor_pins();
        // This placeholder is private. It also anchors a pending pin change.
        messages.push(json!({"role":"user","content":""}));
        media::expand(&db.obj, &state, &mut messages, &config)?;
        state.book.render(&mut messages)?;
        let mut req = json!({"messages":messages,"tools":opt.policy.shown(&state),"tool_choice":"auto",
            "metadata":{"session_id":db.id,"branch_id":db.branch,"turn_id":state.turn},
            "stream":opt.stream,"seed":opt.seed,"max_tokens":opt.per_call.min(opt.tokens)});
        opt.configure(&mut req);
        let mut snapshot = Self {
            id,
            req,
            config,
            setup: Some(Setup {
                settings: opt.settings.clone(),
                handles: state.edit_handles,
                skill: opt.policy.skill.clone(),
                previous,
            }),
            admitted: None,
        };
        if !snapshot.config.is_null() {
            snapshot.bind();
        }
        Ok(snapshot)
    }

    // /check may start before the first model listing. Apply the same
    // session limits and text-only policy when the binding becomes known.
    pub(super) async fn configure(&mut self, backend: &Backend) -> Result<()> {
        self.config = self
            .setup
            .as_ref()
            .context("missing side settings")?
            .settings
            .limit(backend.config().await?)?;
        self.bind();
        Ok(())
    }

    fn bind(&mut self) {
        let setup = self.setup.take().unwrap();
        let req = &mut self.req;
        req["model"] = json!(backend::chat_model(&self.config));
        if req["stream"] == false {
            self.config["h20_side"] = json!(false);
        }
        if let Some(head) = setup.previous
            && head.binding == self.config["fingerprint"]
            && self.config["h20_side"] == true
        {
            req["messages"][0] = head.system.clone();
            let fields = req.as_object_mut().unwrap();
            for key in TEMPLATE_FIELDS {
                fields.remove(key);
            }
            fields.extend(head.fields.clone());
        } else {
            let system = context::local_system(setup.handles, setup.skill.as_deref(), &self.config);
            req["messages"][0] = json!({"role":"system","content":system});
            if self.config["text_only"] == true {
                req["tools"] = json!([]);
            }
        }
    }
}

#[test]
fn cold_text_only_binding_uses_the_main_system_and_ignores_stale_tools() {
    let system = context::local_system(true, Some("skill"), &json!({"text_only":true}));
    let previous = Header::capture(
        1,
        &json!({"metadata":{"turn_id":1},"messages":[{"role":"system","content":"stale"}],
            "tools":[{"type":"function"}],"reasoning_effort":"low"}),
        &json!({"h20_side":true,"fingerprint":"old"}),
    );
    let mut snapshot = Snapshot {
        id: 2,
        req: json!({"stream":true, "messages":[null], "tools":[{}], "reasoning_effort":"high"}),
        config: json!({"text_only":true, "h20_side":true, "fingerprint":"new"}),
        setup: Some(Setup {
            settings: Default::default(),
            handles: true,
            skill: Some("skill".into()),
            previous,
        }),
        admitted: None,
    };
    snapshot.bind();
    assert_eq!(snapshot.req["messages"][0]["content"], system);
    assert_eq!(snapshot.req["tools"], json!([]));
    assert_eq!(snapshot.req["reasoning_effort"], "high");
}
