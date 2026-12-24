mod support;

use support::{compile_err, wrap_action, wrap_condition, wrap_trigger};

const REFUSAL_INDENT: &str = "    ";

fn every_refusal_is_as_written(table: &str, document: fn(&str) -> String) {
    let lines: Vec<&str> = table.lines().collect();
    assert!(lines.len() > 1 && lines.len().is_multiple_of(2), "a snippet and its refusal, line by line");
    for entry in lines.chunks(2) {
        let told = compile_err(&document(entry[0])).to_string();
        assert_eq!(Some(told.as_str()), entry[1].strip_prefix(REFUSAL_INDENT), "{}", entry[0]);
    }
}

#[test]
fn every_refusal_of_a_trigger_stands_where_the_fault_is() {
    every_refusal_is_as_written(include_str!("refusals/triggers.txt"), wrap_trigger);
}

#[test]
fn every_refusal_of_a_condition_stands_where_the_fault_is() {
    every_refusal_is_as_written(include_str!("refusals/conditions.txt"), wrap_condition);
}

#[test]
fn every_refusal_of_an_action_stands_where_the_fault_is() {
    every_refusal_is_as_written(include_str!("refusals/actions.txt"), wrap_action);
}

#[test]
fn every_refusal_of_a_document_stands_where_the_fault_is() {
    every_refusal_is_as_written(include_str!("refusals/documents.txt"), |line| line.replace("\\n", "\n"));
}
