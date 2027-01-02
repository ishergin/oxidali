use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StatsBusBusyCausesDto {
    pub rejected_total: u32,
    pub voided_total: u32,
    pub acquire_deadline_total: u32,
    pub power_down_total: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StatsRunAbortCausesDto {
    pub ended_total: u32,
    pub deadline_total: u32,
    pub closed_total: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StatsOperationFailureCausesDto {
    pub undelivered_total: u32,
    pub reported_total: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StatsProbeEndingCausesDto {
    pub refused_total: u32,
    pub no_verdict_total: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StatsIgnoredEventCausesDto {
    pub nothing_to_project_total: u32,
    pub unresolved_total: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StatsCrossedCommandCausesDto {
    pub overtaken_total: u32,
    pub run_again_total: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StatsMqttCommandCausesDto {
    pub retained_total: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StatsCausesDto {
    pub dali_bus_busy: StatsBusBusyCausesDto,
    pub apply_runs_aborted: StatsRunAbortCausesDto,
    pub operations_failed: StatsOperationFailureCausesDto,
    pub health_probes: StatsProbeEndingCausesDto,
    pub projector_ignored: StatsIgnoredEventCausesDto,
    pub cluster_commands_crossed: StatsCrossedCommandCausesDto,
    pub mqtt_commands: StatsMqttCommandCausesDto,
}

declare_widest_dtos! {
    StatsBusBusyCausesDto { rejected_total, voided_total, acquire_deadline_total, power_down_total }
    StatsRunAbortCausesDto { ended_total, deadline_total, closed_total }
    StatsOperationFailureCausesDto { undelivered_total, reported_total }
    StatsProbeEndingCausesDto { refused_total, no_verdict_total }
    StatsIgnoredEventCausesDto { nothing_to_project_total, unresolved_total }
    StatsCrossedCommandCausesDto { overtaken_total, run_again_total }
    StatsMqttCommandCausesDto { retained_total }
    StatsCausesDto {
        dali_bus_busy = StatsBusBusyCausesDto::widest(),
        apply_runs_aborted = StatsRunAbortCausesDto::widest(),
        operations_failed = StatsOperationFailureCausesDto::widest(),
        health_probes = StatsProbeEndingCausesDto::widest(),
        projector_ignored = StatsIgnoredEventCausesDto::widest(),
        cluster_commands_crossed = StatsCrossedCommandCausesDto::widest(),
        mqtt_commands = StatsMqttCommandCausesDto::widest(),
    }
}

pub trait StatsCausesHttpState: Send + Sync {
    fn stats_causes_dto(&self) -> StatsCausesDto;
}

#[cfg(test)]
mod tests {
    use super::*;

    const DTO_CEILING_BYTES: usize = 64;
    const BODY_CEILING_BYTES: usize = 640;

    #[test]
    fn the_dto_stays_within_its_ceiling() {
        let bytes = core::mem::size_of::<StatsCausesDto>();
        assert!(bytes <= DTO_CEILING_BYTES, "StatsCausesDto is {bytes} B of {DTO_CEILING_BYTES} B");
    }

    #[test]
    fn the_worst_case_body_stays_within_its_ceiling() {
        let body = serde_json::to_string(&StatsCausesDto::widest()).expect("the DTO serializes");
        eprintln!("worst-case stats causes body: {} B of {BODY_CEILING_BYTES} B", body.len());
        assert!(body.len() <= BODY_CEILING_BYTES, "{} B of {BODY_CEILING_BYTES} B: {body}", body.len());
    }
}
