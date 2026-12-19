//! Public text branching cannot enable the private score channel.
use super::*;

pub(super) fn scores(
    config: &Value,
    native: bool,
    declared: impl Fn(&str, Fact) -> Result<Fact>,
    mut add: impl FnMut(&'static str, Fact, Fact),
) -> Result<()> {
    let allowed = native
        && config["ngram"]["primary_sha256"] == registry::PRIMARY
        && config["h20_side"] == true
        && config["seqs"] == 1
        && config["text_only"] != true
        && config["mmproj"] != true;
    for name in ["private_group", "raw_pair"] {
        add(
            name,
            LOCAL,
            if allowed {
                declared(name, ABSENT)?
            } else {
                ABSENT
            },
        );
    }
    Ok(())
}
