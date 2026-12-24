mod support;

use support::compile_ok;

#[test]
fn a_stored_document_of_every_kind_compiles_to_the_model_it_compiled_to_before() {
    let set = compile_ok(include_str!("stored/every_kind.rules"));
    let kept = include_str!("stored/every_kind.model");
    let model: Vec<String> = set
        .blocks
        .iter()
        .map(|block| format!("{block:?}"))
        .chain(set.rules.iter().map(|rule| format!("{rule:?}")))
        .collect();
    let kept: Vec<&str> = kept.lines().collect();
    assert_eq!(model.len(), kept.len());
    for (now, before) in model.iter().zip(kept) {
        assert_eq!(now, before);
    }
}
