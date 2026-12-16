//! Requests the host can answer itself. Every word has to belong to the pattern, so an
//! object ("test the parser"), a quote or a negation sends the line to the model.
use std::sync::atomic::{AtomicBool, Ordering};

static WIDE: AtomicBool = AtomicBool::new(false);
/// `--direct-intents`. Without it only the original fixed sentences are recognized.
pub fn widen() {
    WIDE.store(true, Ordering::Relaxed);
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Intent {
    Status,
    Rerun,
    Why,
    Free,
    Configure(String),
    Explain(&'static str),
    Swarm,
}

pub fn classify(text: &str) -> Option<Intent> {
    fixed(text).or_else(|| WIDE.load(Ordering::Relaxed).then(|| wide(text))?)
}

fn fixed(text: &str) -> Option<Intent> {
    Some(match text.trim().to_lowercase().as_str() {
        "hast du das getestet?"
        | "hast du es getestet?"
        | "did you test it?"
        | "did you test this?"
        | "funktioniert das jetzt?"
        | "does it work now?"
        | "wie weit bist du?"
        | "status?"
        | "status" => Intent::Status,
        "teste nochmal"
        | "teste nochmal."
        | "teste es bitte nochmal."
        | "teste es nochmal"
        | "test again"
        | "test it again." => Intent::Rerun,
        "warum haben wir das verworfen?" | "why did we reject it?" => Intent::Why,
        _ => return None,
    })
}

fn words(text: &str) -> Option<Vec<String>> {
    let text = text.trim();
    // Quotes, code, paths and assignments talk about something else than this session.
    if text.len() > 120 || text.contains(['\n', '"', '„', '“', '”', '«', '`', '=', '/', '\\', ':'])
    {
        return None;
    }
    let end = text.trim_end_matches(['?', '.', '!', ' ']);
    if end.contains(['?', '!', '.']) {
        return None;
    }
    let mut out = vec![];
    for w in end.split(|c: char| c.is_whitespace() || matches!(c, ',' | '-')) {
        let w = w
            .to_lowercase()
            .replace('ä', "ae")
            .replace('ö', "oe")
            .replace('ü', "ue")
            .replace('ß', "ss")
            .replace(['\'', '’'], "");
        if !matches!(w.as_str(), "" | "bitte" | "please" | "denn" | "eigentlich") {
            out.push(w);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn has(words: &[String], list: &str) -> bool {
    list.split(' ').any(|x| words.iter().any(|w| w == x))
}
fn only(words: &[String], list: &str) -> bool {
    words.iter().all(|w| list.split(' ').any(|x| x == w))
}
fn size(word: &str) -> bool {
    word.strip_suffix('k')
        .is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()))
}

fn wide(text: &str) -> Option<Intent> {
    let w = words(text)?;
    if has(
        &w,
        "nicht nichts kein keine keinen nie not dont never no without ohne",
    ) {
        return None;
    }
    let first = &w[..1];
    if status(&w, first) {
        return Some(Intent::Status);
    }
    let again = has(&w, "nochmal nochmals erneut again rerun")
        || (has(&w, "noch") && has(&w, "mal einmal"))
        || (has(&w, "once") && has(&w, "more"))
        || (has(&w, "re") && has(&w, "run"))
        || (has(&w, "neu") && has(first, "starte start"));
    if again
        && has(&w, "teste testen test tests check pruefe pruef")
        && only(
            &w,
            "teste testen test tests es das noch mal nochmal nochmals einmal erneut neu lass lasse die laufen fuehre fuehr aus starte start pruefe pruef check den again it this run the rerun re once more suite",
        )
    {
        return Some(Intent::Rerun);
    }
    if has(first, "warum wieso weshalb why")
        && has(
            &w,
            "verworfen abgelehnt reject rejected drop dropped discard discarded",
        )
        && only(
            &w,
            "warum wieso weshalb haben wir das es verworfen abgelehnt wurde why did we reject it that this was rejected drop dropped discard discarded",
        )
    {
        return Some(Intent::Why);
    }
    if has(&w, "kontext context token tokens")
        && has(
            &w,
            "frei freier noch uebrig voll left free full remaining used",
        )
        && only(
            &w,
            "wie viel wieviel viele kontext ist noch frei freier habe ich haben wir uebrig voll der im platz tokens token sind how much context is left free do we i have full the many are room in remaining of window used",
        )
    {
        return Some(Intent::Free);
    }
    if let Some(fields) = configure(&w, first) {
        return Some(Intent::Configure(fields));
    }
    let how =
        (has(first, "wie") && has(&w[1..], "ich")) || (has(first, "how") && has(&w[1..], "i"));
    let known = |w: &String| {
        size(w)
            || only(
                std::slice::from_ref(w),
                "wie wuerde kann ich den swarm ein einschalten schalte aktivieren aktiviere effort aendern aendere stelle kontext um verkleinern vergroessern einstellen umstellen how would do can i the enable turn on change set to context lower raise size window",
            )
    };
    if how && w.iter().all(known) {
        return Some(Intent::Explain(if has(&w, "swarm") {
            "swarm"
        } else if has(&w, "effort") {
            "effort"
        } else if has(&w, "kontext context") || w.iter().any(|w| size(w)) {
            "context"
        } else {
            return None;
        }));
    }
    if has(&w, "swarm")
        && has(first, "nutze nimm verwende benutze mach use run")
        && has(&w, "fix aufgabe task das it this")
        && only(
            &w,
            "nutze nimm verwende benutze mach fuer diesen fix diese aufgabe den swarm das mit dem use the for this task run with it",
        )
    {
        return Some(Intent::Swarm);
    }
    None
}

fn status(w: &[String], first: &[String]) -> bool {
    let w = if first[0] == "und" && w.len() > 1 {
        &w[1..]
    } else {
        w
    };
    let first = &w[..1];
    (has(w, "getestet")
        && only(
            w,
            "hast du das es getestet wurde wurden ist sind schon bereits auch wirklich worden alles",
        ))
        || (has(first, "sind laufen haben hat hast wurden")
            && has(w, "test tests")
            && only(
                w,
                "sind die tests gruen laufen durch alle durchgelaufen haben bestanden hat der test geklappt hast du lassen ausgefuehrt gelaufen schon",
            ))
        || (has(first, "funktioniert geht laeuft klappt")
            && w.len() > 1
            && only(&w[1..], "das es jetzt nun alles endlich"))
        || (has(w, "weit stand status fertig")
            && only(
                w,
                "wie weit bist du schon ist der stand status was aktuelle fertig",
            ))
        || (has(first, "did have has was is tested")
            && has(w, "test tested")
            && only(
                w,
                "did you test it this that have tested yet has been was is actually already really",
            ))
        || (has(first, "are do did have")
            && has(w, "tests pass")
            && only(
                w,
                "are the tests passing all green do pass did that this run you",
            ))
        || (has(first, "does is")
            && has(w, "work working")
            && only(w, "does is it this that work working now everything"))
        || (has(w, "far status done")
            && only(
                w,
                "how far are you along done whats what is the current status",
            ))
}

fn configure(w: &[String], first: &[String]) -> Option<String> {
    if !has(
        first,
        "setze setz stell stelle mach mache schalte aendere nimm set use switch change effort kontext context",
    ) {
        return None;
    }
    let mut window = None;
    let mut effort = None;
    for word in w {
        if size(word) {
            if window.replace(word.clone()).is_some() {
                return None;
            }
        } else if has(std::slice::from_ref(word), "off low high xhigh auto") {
            if effort.replace(word.clone()).is_some() {
                return None;
            }
        } else if !only(
            std::slice::from_ref(word),
            "setze setz stell stelle mach mache schalte aendere nimm set use switch change the to auf und and den um kontext context effort setzen window",
        ) {
            return None;
        }
    }
    if effort.is_some() != has(w, "effort") || (window.is_none() && effort.is_none()) {
        return None;
    }
    let mut list = vec![];
    list.extend(window.map(|n| format!("context={n}")));
    list.extend(effort.map(|e| format!("effort={e}")));
    Some(list.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(i: &Option<Intent>) -> &'static str {
        match i {
            Some(Intent::Status) => "status",
            Some(Intent::Rerun) => "rerun",
            Some(Intent::Why) => "why",
            Some(Intent::Free) => "free",
            Some(Intent::Configure(_)) => "configure",
            Some(Intent::Explain(_)) => "explain",
            Some(Intent::Swarm) => "swarm",
            None => "model",
        }
    }

    /// Development lines are named on failure. Of the held-out half only counts are shown.
    #[test]
    fn no_task_is_answered_directly_and_most_questions_are() {
        let data = include_str!("../../../configs/tool-routing/intents.tsv");
        let mut count = std::collections::BTreeMap::<(&str, &str), [usize; 3]>::new();
        for line in data.lines().filter(|l| !l.starts_with('#')) {
            let [split, want, text] = line.split('\t').collect::<Vec<_>>()[..] else {
                panic!("bad line")
            };
            let got = label(&wide(text).or_else(|| fixed(text)));
            let row = count.entry((split, want)).or_default();
            row[0] += 1;
            row[1] += usize::from(got == want);
            // Wrong is worse than missed: an action or answer nobody asked for.
            row[2] += usize::from(got != want && got != "model");
            if split == "dev" && got != want {
                println!("dev: {text:?} is {want}, classified {got}");
            }
        }
        let start = std::time::Instant::now();
        for line in data.lines() {
            std::hint::black_box(wide(line));
        }
        let us = start.elapsed().as_secs_f64() * 1e6 / data.lines().count() as f64;
        println!("{count:?}, {us:.1} us per line");
        assert!(us < 1000.);
        for ((split, want), [n, hit, wrong]) in count {
            assert_eq!(wrong, 0, "{split} {want}: {wrong} of {n} misrouted");
            if want != "model" {
                assert!(hit * 10 >= n * 8, "{split} {want}: {hit} of {n} direct");
            }
        }
    }

    #[test]
    fn fields_are_complete_or_absent() {
        let get = |s| match wide(s) {
            Some(Intent::Configure(f)) => Some(f),
            _ => None,
        };
        assert_eq!(
            get("Setze 64k und Effort low.").unwrap(),
            "context=64k effort=low"
        );
        assert_eq!(get("set effort high").unwrap(), "effort=high");
        for s in [
            "Setze 64k und 32k",
            "Setze low",
            "64k",
            "Setze effort = low",
            "Setze Effort nicht low",
        ] {
            assert_eq!(get(s), None, "{s}");
        }
    }
}
