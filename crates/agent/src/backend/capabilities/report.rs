//! Materialize diagnostics only on request, never inside generation.
use super::*;

impl Capabilities {
    pub fn report(&self, fingerprint: &str, opts: &Options, no_tools: bool) -> Value {
        let mut rows = self.rows.clone();
        let permission = |allowed, reason| {
            if allowed {
                fact(Verified, "session policy", "allowed by session")
            } else {
                fact(Unsupported, "session policy", reason)
            }
        };
        let stream = rows["streaming"];
        rows.insert(
            "streaming",
            decide(
                stream.format,
                stream.backend,
                permission(opts.stream, "--non-stream"),
                false,
            ),
        );
        for key in ["tools", "tool_results", "parallel_calls"] {
            let r = rows[key];
            rows.insert(
                key,
                decide(
                    r.format,
                    r.backend,
                    permission(!no_tools, "--no-tools"),
                    false,
                ),
            );
        }
        let r = rows["tools"];
        for (name, allowed, reason) in [
            ("edit", opts.policy.edit, "requires isolated-edit"),
            ("run_check", opts.policy.check.is_some(), "requires --check"),
        ] {
            rows.insert(
                name,
                decide(
                    r.format,
                    r.backend,
                    if no_tools {
                        r.session
                    } else {
                        permission(allowed, reason)
                    },
                    false,
                ),
            );
        }
        for name in ["checkpoint", "restore"] {
            let r = rows[name];
            rows.insert(
                name,
                decide(
                    r.format,
                    r.backend,
                    permission(opts.experiments.checkpoint, "requires --checkpoint"),
                    false,
                ),
            );
        }
        for (name, n) in [
            ("output", Some(opts.per_call.min(opts.tokens))),
            ("sequence", opts.settings.window),
        ] {
            if let Some(n) = n {
                let r = rows[name];
                rows.insert(
                    name,
                    decide(r.format, r.backend, permission(true, "").limit(n), false),
                );
            }
        }
        let quality = fact(Unknown, "none", "no quality measurement for this profile");
        rows.insert("json_object", self.json_decision());
        json!({"schema":1,"valid_for":fingerprint,"features":rows,
            "quality":{"valid_tools":quality,"task_success":quality,"pin_compliance":quality}})
    }
}
