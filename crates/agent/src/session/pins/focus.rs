//! Optional retrieval of relevant standing instructions at a new user turn.
//! Only the pin table supplies these excerpts. They are never executable.
use super::*;

fn mentions(text: &str, query: &str) -> bool {
    let boundary = |c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-');
    text.match_indices(query).any(|(i, _)| {
        text[..i].chars().next_back().is_none_or(boundary)
            && text[i + query.len()..].chars().next().is_none_or(boundary)
    })
}

impl State {
    pub fn anchor_for(&mut self, input: &str) {
        self.migrate_pins();
        if self.book.emitted != self.book.revision {
            self.anchor_pins();
            return;
        }
        if self.book.entries.is_empty() {
            return;
        }
        let query = input;
        if !(3..=128).contains(&query.len())
            || !query
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
            || !query.contains(char::is_numeric)
            || !query.contains(char::is_alphabetic)
        {
            return;
        }
        let mut active = Vec::new();
        let mut bytes = 0;
        let mut revoked = false;
        for entry in &self.book.entries {
            if mentions(&entry.text, query) {
                if entry.active {
                    bytes += entry.text.len();
                    if bytes > 1024 {
                        return;
                    }
                    active.push(&entry.text);
                } else {
                    revoked = true;
                }
            }
        }
        let cue = if !active.is_empty() {
            // Keep each rule on its own line. Literal controls, frame markers
            // and special token delimiters must remain data at user priority.
            let mut lines = Vec::new();
            for rule in active {
                let text = json!(rule).to_string();
                lines.push(
                    text[1..text.len() - 1]
                        .replace('<', "\\u003c")
                        .replace('>', "\\u003e")
                        .replace('[', "\\u005b")
                        .replace(']', "\\u005d"),
                );
            }
            let text = lines.join("\n");
            if text.len() > 1024 {
                return;
            }
            // Single lookup among unrelated pins needs only the matching
            // instruction. For overlapping rules make precedence explicit.
            if lines.len() == 1 && self.book.entries.iter().filter(|e| e.active).count() > 1 {
                format!("[User lookup v1]\n{text}")
            } else {
                format!("[User focus v1]\n{text}")
            }
        } else if revoked {
            "[User reminder v1]\nAll pins mentioning this input have been revoked. Use the original user fallback for unmatched inputs. Do not copy previous assistant replies.\n[End user reminder]\n".to_string()
        } else {
            return;
        };
        let ordinal = self.messages.iter().filter(|m| m["role"] == "user").count();
        self.book.frames.entry(ordinal).or_insert(cue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(s: &mut State, text: &str) -> Vec<Value> {
        s.anchor_for(text);
        s.messages.push(json!({"role":"user","content":text}));
        let mut output = s.messages.to_vec();
        s.book.render(&mut output).unwrap();
        output
    }

    #[test]
    fn only_whole_literals_in_current_entries() {
        let mut s = State::default();
        s.update_pin("one", Some("For 水色-1 use <blue>."), 1, "a")
            .unwrap();
        s.update_pin("two", Some("For 水色-11 use red."), 2, "b")
            .unwrap();
        turn(&mut s, "start");
        let before = turn(&mut s, "水色-1");
        let hint = before.last().unwrap()["content"].as_str().unwrap();
        assert!(hint.contains("blue") && !hint.contains("red") && !hint.contains('<'));
        assert!(hint.starts_with("水色-1\n"));
        assert_eq!(s.messages.last().unwrap()["content"], "水色-1");
        s.update_pin("one", None, 3, "c").unwrap();
        turn(&mut s, "changed");
        let mut s: State = crate::session::parts::roundtrip(&s);
        let now = turn(&mut s, "水色-1");
        assert_eq!(now[..2], before);
        let last = now.last().unwrap()["content"].as_str().unwrap();
        assert!(last.contains("revoked") && !last.contains("blue"));
        for input in [
            "水色",
            "A水色-11",
            " 水色-1",
            "水色-1 ",
            "water",
            "水色-11\nxx",
        ] {
            assert_eq!(turn(&mut s, input).last().unwrap()["content"], input);
        }
    }

    #[test]
    fn no_partial_excerpt_or_new_authority() {
        let mut s = State::default();
        s.update_pin("one", Some("alpha1 beta"), 1, "a").unwrap();
        s.update_pin("two", Some(&"alpha1 ".repeat(200)), 2, "b")
            .unwrap();
        turn(&mut s, "start");
        assert_eq!(turn(&mut s, "alpha1").last().unwrap()["content"], "alpha1");
    }
}
