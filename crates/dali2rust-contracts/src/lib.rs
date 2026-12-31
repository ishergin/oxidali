pub mod bus;
pub mod msg;
pub mod source_id;

pub use source_id::{
    awaits_a_confirmation, cluster_correlation, cluster_number, is_cluster_repeat, mass_correlation, rule_depth_behind, rules_chain_correlation, rules_chain_depth, rules_echo_correlation,
    CORRELATION_NONE, SOURCE_ID_UNSPECIFIED,
};

#[cfg(test)]
mod ha_stage2_contract_tests;
