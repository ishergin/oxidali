export interface ErrorBody {
  error: string
  message?: string
}

export type LogLevel = 'error' | 'warn' | 'info' | 'debug' | 'trace'

export interface StatusFlags {
  raw: number
  lamp_failure: boolean
  gear_failure: boolean
  lamp_on: boolean
  limit_error: boolean
  fade_running: boolean
  reset_state: boolean
  missing_short_address: boolean
  power_cycle_seen: boolean
}

export interface FailureStatus {
  raw: number
  lamp_failure: boolean
  gear_failure: boolean
  communication_failure: boolean
  source: string
}

export interface CapabilityFlags {
  brightness: boolean
  cct: boolean
  xy: boolean
  rgb: boolean
  rgbwaf: boolean
  scenes: boolean
  groups: boolean
}

export type PowerState = 'on' | 'off' | 'unknown'

export type OverrideSource = 'discovered' | 'manual_override'

export interface Xy {
  x: number
  y: number
}

export interface Rgb {
  r: number
  g: number
  b: number
}

export interface Waf {
  w: number
  a: number
  f: number
}

export interface RuntimeState {
  power: PowerState | string
  level: number | null
  color_mode: string
  color_temperature_kelvin: number | null
  xy: Xy | null
  rgb: Rgb | null
  waf?: Waf | null
  status: StatusFlags | null
  failure_status: FailureStatus | null
  value_source: string | null
  last_seen_ms: number | null
  last_dapc_source: string | null
  error: { code: string } | null
}

export interface ObservedValue<T = number> {
  value: T
  source: 'readback' | 'write_confirmed' | string
  last_read_ms?: number | null
  last_write_confirmed_ms?: number | null
}

export type AttributeSection = Record<string, ObservedValue<unknown>>
export type Attributes = Record<string, AttributeSection>

export interface BankReading {
  value: number | null
  not_implemented: boolean
  temporarily_unavailable: boolean
  tmask_since_ms?: number | null
  saturated: boolean
}

export interface ImplementedParts {
  raw: number
  parts: number[] | null
}

export interface BusUnitConfiguration {
  raw: number
  class: string
  emergency_type?: string
}

export interface MemoryBusUnit {
  configuration?: ObservedValue<BusUnitConfiguration>
  implemented_parts?: ObservedValue<ImplementedParts>
}

export interface LuminaireValue {
  raw: number
  value: number | null
  part209_implemented: boolean
}

export interface MemoryLuminaire {
  content_format_id?: ObservedValue<number>
  year?: ObservedValue<LuminaireValue>
  week?: ObservedValue<LuminaireValue>
  nominal_input_power_w?: ObservedValue<LuminaireValue>
  power_at_minimum_w?: ObservedValue<LuminaireValue>
  nominal_min_ac_voltage_v?: ObservedValue<LuminaireValue>
  nominal_max_ac_voltage_v?: ObservedValue<LuminaireValue>
  nominal_light_output_lm?: ObservedValue<LuminaireValue>
  cri?: ObservedValue<LuminaireValue>
  cct_kelvin?: ObservedValue<LuminaireValue>
  light_distribution_type?: ObservedValue<LuminaireValue>
  luminaire_colour?: ObservedValue<string>
  luminaire_identification?: ObservedValue<string>
  light_distribution?: ObservedValue<string>
  oem_name?: ObservedValue<string>
  customer_stocking_number?: ObservedValue<string>
  lamp_current_ma?: ObservedValue<LuminaireValue>
  free_use?: ObservedValue<string>
}

type LuminaireLeafKey<T> = {
  [K in keyof MemoryLuminaire]-?: MemoryLuminaire[K] extends ObservedValue<T> | undefined ? K : never
}[keyof MemoryLuminaire]

export type LuminaireNumberKey = LuminaireLeafKey<LuminaireValue>
export type LuminaireTextKey = LuminaireLeafKey<string>

export type MemoryLuminairePatch = Partial<Record<LuminaireNumberKey, number> & Record<LuminaireTextKey, string>>

export interface EnergyBank {
  bank_version?: ObservedValue<number>
  energy?: ObservedValue<BankReading>
  energy_scale?: ObservedValue<number>
  power?: ObservedValue<BankReading>
  power_scale?: ObservedValue<number>
}

export interface MemoryEnergy {
  active?: EnergyBank
  apparent?: EnergyBank
  loadside?: EnergyBank
}

export interface Condition {
  flag?: ObservedValue<BankReading>
  counter?: ObservedValue<BankReading>
}

export interface GearDiagnostics {
  bank_version?: ObservedValue<number>
  operating_time_s?: ObservedValue<BankReading>
  output_current_percent?: ObservedValue<BankReading>
  output_power_limitation?: Condition
  overall_failure?: Condition
  overvoltage?: Condition
  power_factor_centi?: ObservedValue<BankReading>
  start_counter?: ObservedValue<BankReading>
  supply_frequency_hz?: ObservedValue<BankReading>
  supply_voltage_decivolt?: ObservedValue<BankReading>
  temperature_offset60?: ObservedValue<BankReading>
  thermal_derating?: Condition
  thermal_shutdown?: Condition
  undervoltage?: Condition
}

export interface SourceDiagnostics {
  bank_version?: ObservedValue<number>
  current_milliamp?: ObservedValue<BankReading>
  on_time_resettable_s?: ObservedValue<BankReading>
  on_time_s?: ObservedValue<BankReading>
  open_circuit?: Condition
  overall_failure?: Condition
  short_circuit?: Condition
  start_counter?: ObservedValue<BankReading>
  start_counter_resettable?: ObservedValue<BankReading>
  temperature_offset60?: ObservedValue<BankReading>
  thermal_derating?: Condition
  thermal_shutdown?: Condition
  voltage_decivolt?: ObservedValue<BankReading>
}

export interface LuminaireMaintenance {
  bank_version?: ObservedValue<number>
  rated_life_kilohours?: ObservedValue<BankReading>
  rated_starts_hundreds?: ObservedValue<BankReading>
  reference_temperature_offset60?: ObservedValue<BankReading>
}

export interface MemoryDiagnostics {
  control_gear?: GearDiagnostics
  light_source?: SourceDiagnostics
  luminaire?: LuminaireMaintenance
}

export interface ControllerSummary {
  controller_id: string
  node_id: string | null
  firmware_version: string
  target_mcu: string
  uptime_ms: number
  network: { hostname: string | null; ip: string | null; mac: string | null }
  home_assistant: {
    enabled: boolean
    connected: boolean
    broker_url: string
    own_topics_refused: string[]
    cluster_face: ClusterFace
  }
  cluster: { enabled: boolean }
  adapter_count: number
  hydrated: boolean
}

export interface Health {
  status: 'ok' | 'degraded' | 'down'
  uptime_seconds: number
  version: string
  role?: 'active' | 'standby'
  quiescent?: boolean
}

export type HaDevice = 'controller' | 'cluster'

export interface Adapter {
  adapter_id: number
  name: string
  enabled: boolean
  limits: { virtual_lamps: number; groups: number; scenes: number }
  bus_status: string
  scene_select_ha_device: HaDevice
}

export interface MemoryBankRange {
  start: number
  length: number
}

export interface MemoryBankSummary {
  bank: number
  total_bytes_read: number
  last_read_ms: number | null
  ranges: MemoryBankRange[]
}

export interface ExtendedVersion {
  device_type: number
  version_number: number | null
}

export interface PhysicalDeviceCore {
  adapter_id: number
  short_address: number
  now_ms: number
  random_address?: number | null
  name: string
  notes?: string | null
  device_type_discovered: string
  device_type_override?: string | null
  device_type_effective: string
  device_type_source: OverrideSource
  supported_device_types?: number[]
  extended_versions?: ExtendedVersion[]
  color_mode_discovered: string
  color_mode_override?: string | null
  color_mode_effective: string
  color_mode_source: OverrideSource
  dt8_auto_activation_repair: boolean
  dt8_rgbwaf_control_assert: boolean
  state: RuntimeState
  capabilities: CapabilityFlags
  color_temperature_range?: ColorTemperatureRange | null
  policy_mismatch?: boolean
}

export interface PhysicalDeviceSummary {
  short_address: number
  random_address?: number | null
  name: string
  device_type_effective: string
  color_mode_effective: string
  capabilities: CapabilityFlags
  state: RuntimeState
  groups_membership?: number | null
  gtin?: number | null
  identification_number?: number | null
}

export interface PhysicalDeviceAttributes {
  short_address: number
  now_ms: number
  attributes: Attributes
}

export interface PhysicalDeviceMemoryBanks {
  short_address: number
  now_ms: number
  memory_banks: MemoryBankSummary[]
}

export interface ColorTemperatureRange {
  min_kelvin: number
  max_kelvin: number
}

export interface PhysicalDeviceList {
  now_ms: number
  adapter_id: number
  physical_devices: PhysicalDeviceSummary[]
}

export interface RedundancySettings {
  enabled: boolean
  role: 'primary' | 'standby'
  probe_interval_ms: number
  takeover_after_missed: number
  boot_listen_ms: number
  peer_device_short_address: number | null
  peer_url: string
}

export interface ClusterBlock {
  first: number
  last: number
}

export interface ClusterSettings {
  enabled: boolean
  cluster_name: string
  node_number: number
  port: number
  wire_same_as: number | null
  forward_operator: boolean
  forward_home_assistant: boolean
  forward_hcl: boolean
  forward_foreign_master: boolean
  forward_rules: boolean
  accept_all_lamps: boolean
  send_all_lamps: boolean
  wire_protection: boolean
  share_input_events: boolean
  read_only: boolean
  block: ClusterBlock
}

export type ClusterSettingsPatch = Partial<Omit<ClusterSettings, 'read_only' | 'block'>>

export type ClusterOwnState =
  | 'off'
  | 'no_address'
  | 'bind_failed'
  | 'standby'
  | 'listening'
  | 'waiting'
  | 'running'

export interface ClusterWireOwner {
  node: number
  board: string
  this_node: boolean
}

export interface ClusterOwn {
  state: ClusterOwnState
  node_number: number
  wire: number
  board: string | null
  boot_epoch: number | null
  wire_owner: ClusterWireOwner | null
  split_pair: boolean
  wire_chain: boolean
  unprotected_wire: boolean
  number_held_by: string | null
  yields_number: boolean
  block: ClusterBlockState
  home_assistant_face: ClusterFace
}

export type ClusterFaceState =
  | 'off'
  | 'pending'
  | 'publishing'
  | 'another_node_publishes'

export interface ClusterFace {
  state: ClusterFaceState
  node: number | null
}

export type ClusterBlockState = 'off' | 'passive' | 'listening' | 'contested' | 'settled'

export interface ClusterNode {
  node: number
  board: string
  address: string
  installation: string
  wire: number
  wire_protection: boolean
  home_assistant_face: boolean | null
  cluster_lamps: boolean | null
  shares_inputs: boolean | null
  heard: boolean
  age_ms: number
  sequence_gaps: number
  split: boolean
}

export type ClusterIgnoredReason = 'other_cluster' | 'waiting' | 'number_held'

export interface ClusterIgnored {
  board: string
  address: string
  node: number
  reason: ClusterIgnoredReason
  cluster_name: string | null
  age_ms: number
}

export interface ClusterStatus {
  own: ClusterOwn
  nodes: ClusterNode[]
  ignored: ClusterIgnored[]
}

export type ClusterInfoSource = 'own' | 'cached' | 'stale' | 'copy'

export interface ClusterInfoNode {
  node: number
  source: ClusterInfoSource
  set: number | null
  age_ms: number | null
  channels: number
  scenes: number
  channel_parts: number
  scene_parts: number
  skipped: number
}

export interface ClusterBirthMark {
  generation: number
  nonce: number
}

export interface ClusterPartRecord {
  number: number
  birth_mark: ClusterBirthMark
}

export interface ClusterPart {
  adapter: number
  group?: number
  scene?: number
  record: ClusterPartRecord
  send: boolean
  accept: boolean
  revision: number
  taken: boolean
  lamps: ClusterPartLampMark[]
}

export type ClusterLampMark = 'written' | 'waiting' | 'leaving'

export interface ClusterPartLampMark {
  virtual_lamp_id: number
  mark: ClusterLampMark
}

export type ClusterPartLink = 'live' | 'orphan' | 'unknown'

export interface ClusterOwnPart extends ClusterPart {
  link: ClusterPartLink
}

export type ClusterWireHolding = 'other_record' | 'nothing'

export interface ClusterWireFault {
  node: number
  holds: ClusterWireHolding
}

export interface ClusterPartState {
  on: boolean | null
  commanded: boolean | null
  lit: number | null
  known: number | null
  members: number | null
  fresh: boolean
}

export interface ClusterNodePart extends ClusterPart {
  node: number
  source: ClusterInfoSource
  link: ClusterPartLink
  wire_fault: ClusterWireFault | null
  state?: ClusterPartState
}

export interface ClusterInfo {
  nodes: ClusterInfoNode[]
}

export interface ClusterInputOwner {
  controller_id: string
  discovery_prefix: string
}

export interface ClusterInputsNode {
  node: number
  source: ClusterInfoSource
  set: number | null
  age_ms: number | null
  device_count: number
}

export interface ClusterInputRuntime {
  last_event: string | null
  last_event_info: number | null
  input_value: number | null
  age_ms: number | null
}

export interface ClusterInputInstance {
  instance_number: number
  instance_type: number | null
  instance_type_name: string | null
  instance_groups: (number | null)[]
  runtime: ClusterInputRuntime
}

export interface ClusterInputDevice {
  node: number
  source: ClusterInfoSource
  adapter_id: number
  short_address: number
  name: string | null
  present: boolean
  instance_count: number
  ha_entity: boolean
}

export interface ClusterInputDeviceInstances extends ClusterInputDevice {
  instances: ClusterInputInstance[]
}

export interface ClusterNodeInputs extends ClusterInputsNode {
  owner: ClusterInputOwner | null
  devices: ClusterInputDeviceInstances[]
}

export interface ClusterInputs {
  nodes: ClusterInputsNode[]
}

export interface ClusterInputEvent {
  node: number
  adapter_id: number
  scheme: number
  short_address: number
  device_group: null
  instance_group: number | null
  instance_groups: (number | null)[]
  instance_number: number | null
  instance_type: number | null
  event: string | null
  event_info: number
  value: number
}

export type ClusterRecordKind = 'channel' | 'scene'

export interface ClusterChannelState {
  on: boolean | null
  lit: number
  known: number
  members: number
  parts_unknown: number
}

export type ClusterChannelKind = 'lamps' | 'switch'

export interface ClusterRecord {
  number: number
  kind?: ClusterChannelKind
  home_node: number
  birth_mark: ClusterBirthMark
  name: string
  revision: number
  source: ClusterInfoSource
}

export interface ClusterRecordItem extends ClusterRecord {
  state?: ClusterChannelState
}

export interface ClusterRecordDetail extends ClusterRecordItem {
  parts: ClusterNodePart[]
}

export interface ClusterLampsNode {
  node: number
  source: ClusterInfoSource
  lamps: number
  state_set: number | null
  info_set: number | null
  age_ms: number | null
  sequence_gaps: number | null
}

export interface ClusterLamps {
  nodes: ClusterLampsNode[]
}

export interface ClusterLampAddress {
  node: number
  adapter: number
  lamp: number
}

export interface ClusterLampHomeAssistant {
  unique_id: string
  discovery_topic: string
}

export interface ClusterLamp extends VirtualLamp {
  cluster_address: ClusterLampAddress
  shared: boolean
  source: ClusterInfoSource
  bound: boolean
  observation_age_ms: number | null
  home_assistant: ClusterLampHomeAssistant | null
  channels: ClusterLampChannel[]
}

export interface ClusterLampChannel {
  number: number
  group: number
  mark: ClusterLampMark
}

export interface ClusterNodeLamps {
  node: number
  source: ClusterInfoSource
  lamps: ClusterLamp[]
}

export interface ClusterRecordCreate {
  number?: number
  name?: string
  kind?: ClusterChannelKind
}

export interface ClusterPartWrite {
  record: ClusterPartRecord
  send: boolean
  accept: boolean
  revision?: number
}

export interface ClusterLampsChannel {
  number: number
  birth_mark: ClusterBirthMark
  virtual_lamps: number[]
}

export interface ClusterLampsBatch {
  channels: ClusterLampsChannel[]
}

export interface ClusterGroupHeld {
  gear: number[]
  desired: number[]
  named: number[]
  channel_parts: number[]
}

export interface ClusterGroupName {
  group_id: number
  name: string
}

export interface ClusterAdapterGroupMap {
  adapter_id: number
  occupied: number[]
  held?: ClusterGroupHeld
  names: ClusterGroupName[]
}

export interface ClusterGroupMap {
  node: number
  source: ClusterInfoSource
  adapters: ClusterAdapterGroupMap[]
}

export interface ClusterRelayAccepted {
  operation_id: string
  type: 'cluster_relay'
  status: 'accepted'
  node: number
  nonce?: number
}

export type ClusterRelayOutcome = 'sent' | 'applied' | 'refused' | 'unreachable' | 'unknown' | 'not_applied'

export interface ClusterLampsCell {
  virtual_lamp_id: number
  group_id: number
  action: 'add' | 'remove'
  physical_short_address?: number
  reason?: string
}

export type ClusterLampsStage =
  | 'checking'
  | 'occupied'
  | 'taken'
  | 'reused'
  | 'composed'
  | 'released'
  | 'unknown'
  | 'no_free_group'

export interface ClusterLampsPartStage {
  adapter: number
  channel: number
  group: number | null
  stage: ClusterLampsStage
}

export interface ClusterCommandSent {
  correlation_id: number
  status: string
}

export interface RedundancyTransition {
  now_active: boolean
  reason: string
  detected_at_ms: number
  completed_at_ms: number
  took_ms: number
  last_peer_answer_ms: number
  missed_probes: number
}

export type RedundancyArbitration = {
  defended: number
  worker_stale: number
  answered: number
  suppressed: number
  cell_busy: number
  aborted: number
  window_closed: number
  late: number
  probe_failed: number
  handover_incomplete: number
}

export type RedundancyProbes = {
  published: number
  ingress_rejected: number
  owned: number
  unowned: number
}

export type RedundancyReplication = {
  passes: number
  peer_unreachable: number
  pulled: number
  rejected: number
  reload_publish_failed: number
  wakes_sent: number
  wakes_failed: number
  wakes_received: number
  pending: string[]
  not_taken: RedundancyNotTaken | null
  conflicts: number
  conflict_slices: string[]
  refused: RedundancyRefusedSlice[]
}

export interface RedundancyRefusedSlice extends SliceVersion {
  slice: string
  why: RedundancyRefusalReason
}

export type RedundancyRefusalReason = 'unreadable' | 'device_unknown' | 'device_in_use' | 'unknown'

export type RedundancyNotTaken =
  | 'waiting'
  | 'leading'
  | 'not_paired'
  | 'peer_unreachable'
  | 'peer_redundancy_disabled'
  | 'peer_without_peer_url'
  | 'peer_too_old'
  | 'peer_cannot_read'
  | 'peer_device_unknown'
  | 'peer_device_in_use'

export interface RedundancyState {
  now_ms: number
  enabled: boolean
  peer_url_set: boolean
  role: 'primary' | 'standby'
  active: boolean
  answering: boolean
  lease_remaining_ms: number
  quiescent_remaining_ms: number | null
  controllers_group: number | null
  controllers_group_confirmed: boolean
  armed_buttons: number[]
  takeover_blocked_by: 'armed_buttons' | 'segment_answered' | null
  arbitration: RedundancyArbitration
  probes: RedundancyProbes
  takeovers: number
  stand_downs: number
  role_publish_failed: number
  ignored_events: number
  replication: RedundancyReplication
  peer_version: string | null
  transitions: RedundancyTransition[]
}

export interface PolicyException {
  adapter_id: number
  short_address: number
}

export interface Policies {
  system_failure_level: number | null
  power_on_level: number | null
  apply_on_discovery: boolean
  manages_anything: boolean
  exceptions: PolicyException[]
}

export interface ConfigSliceRow {
  name: string
  bytes: number | null
  crc32: number
  base?: SliceVersion[]
  observed_over?: SliceVersion[]
}

export interface SliceVersion {
  bytes: number
  crc32: number
}

export type BusUnitSetter = 'operator' | 'wire' | 'redundancy' | 'controller'

export interface BusUnitSetBy {
  application_active: BusUnitSetter | null
  device_short_address: BusUnitSetter | null
  power_cycle_notification: BusUnitSetter | null
  random_address: BusUnitSetter | null
  device_groups: BusUnitSetter | null
  operating_mode: BusUnitSetter | null
}

export interface DaliSettings {
  dt8_auto_activation_repair: boolean
  dt8_rgbwaf_control_assert: boolean
  application_active: boolean
  device_short_address: number | null
  power_cycle_notification: boolean
  random_address: number
  device_groups: number[]
  operating_mode: number
  set_by: BusUnitSetBy
}

export interface PhysicalDevicePatch {
  name?: string
  notes?: string | null
  device_type_override?: string | null
  color_mode_override?: string | null
  dt8_auto_activation_repair?: boolean
  dt8_rgbwaf_control_assert?: boolean
}

export interface TargetStateRequest {
  power?: PowerState
  level?: number
  color_mode?: string
  color_temperature_kelvin?: number
  xy?: Xy
  rgb?: Rgb
  rgbwaf?: { r: number; g: number; b: number; w: number; a: number; f: number }
  transition?: { duration_ms: number }
  recall?: 'max_level' | 'min_level'
  dim?: 'up' | 'down' | 'step_up' | 'step_down' | 'on_and_step_up' | 'step_down_and_off' | 'stop_fade'
}

export interface WriteAttributesRequest {
  fade_time_ms?: number
  fade_rate?: number
  power_on_level?: number
  system_failure_level?: number
  extended_fade_time_ms?: number
  tc_coolest_mirek?: number
  tc_warmest_mirek?: number
  min_level?: number
  max_level?: number
  dimming_curve?: number
}

export interface SceneRecallRequest {
  scope: 'group'
  group_id: number
}

export type AttributeGroup =
  | 'runtime_status'
  | 'common_102'
  | 'dt8_color'
  | 'dt6_led'
  | 'groups'
  | 'scenes'
  | 'extended'
  | 'dt7_switching'

export interface AttributeReadsRequest {
  attribute_groups: AttributeGroup[]
  memory_banks?: 'none' | 'identity' | 'profile' | 'all'
}

export interface CommissioningIdentifyRequest {
  short_address: number
}

export interface CommissioningAddressChangeRequest {
  short_address: number
  new_short_address: number
  verify_after_program?: boolean
}

export interface RestoredSlices {
  metadata_and_overrides: boolean
}

export interface CommissioningReplacementRequest {
  failed_short_address: number
  replacement_short_address: number
  restore?: Partial<RestoredSlices>
}

export type CommissioningStepName =
  | 'initialise'
  | 'randomise'
  | 'search-address'
  | 'compare'
  | 'program-short-address'
  | 'verify-short-address'
  | 'query-short-address'
  | 'withdraw'
  | 'terminate'

export interface CommissioningStepRequest {
  scope?: 'all' | 'unaddressed' | 'short'
  short_address?: number
  search_address?: number
}

export type CommissioningStepAnswer =
  | 'address'
  | 'unaddressed'
  | 'multiple'
  | 'none'

export interface CommissioningStepResult {
  success: boolean
  backward_frame?: number
  backward_violation?: boolean
  match?: boolean
  short_address?: number | null
  answer?: CommissioningStepAnswer
}

export type DiscoveryMode =
  | 'scan_known_short_addresses'
  | 'commission_unaddressed'
  | 'refresh_known'

export interface VirtualLamp {
  adapter_id: number
  virtual_lamp_id: number
  name: string
  device_type_effective: string
  device_type_source: OverrideSource
  color_mode_effective: string
  color_mode_source: OverrideSource
  binding?: { physical_short_address: number } | null
  ha_entity_enabled: boolean
  cluster_lamp?: boolean
  ha_device?: HaDevice
  state: RuntimeState
  capabilities: CapabilityFlags
  color_temperature_range?: ColorTemperatureRange | null
}

export interface VirtualLampList {
  adapter_id: number
  virtual_lamps: VirtualLamp[]
}

export interface VirtualLampPatch {
  name?: string | null
  ha_entity_enabled?: boolean
  cluster_lamp?: boolean
  ha_device?: HaDevice
}

export interface Group {
  adapter_id: number
  group_id: number
  name: string
  ha_entity_enabled: boolean
  ha_device: HaDevice
  capabilities_summary: CapabilityFlags
  dirty: boolean
  member_count_desired: number
  member_count_applied: number
}

export interface GroupList {
  adapter_id: number
  groups: Group[]
}

export interface GroupMatrixRow {
  virtual_lamp_id: number
  name: string
  desired: boolean[]
  applied: boolean[]
}

export interface GroupMembershipMatrix {
  adapter_id: number
  groups: { group_id: number; name: string; dirty: boolean }[]
  rows: GroupMatrixRow[]
  dirty: boolean
}

export interface Scene {
  adapter_id: number
  scene_id: number
  name: string
  ha_select_enabled: boolean
  row_count_included: number
  dirty: boolean
}

export interface SceneList {
  adapter_id: number
  scenes: Scene[]
}

export interface SceneRowState {
  included: boolean
  power: PowerState | null
  level: number | null
  color_mode: string | null
  color_temperature_kelvin: number | null
  xy: Xy | null
  rgb: Rgb | null
  waf?: Waf | null
}

export interface SceneMatrixRow {
  virtual_lamp_id: number
  name: string
  capabilities: CapabilityFlags
  desired: SceneRowState
  applied: SceneRowState
  dirty: boolean
}

export interface SceneMatrix {
  adapter_id: number
  scene_id: number
  rows: SceneMatrixRow[]
}

export type OperationStatus =
  | 'accepted'
  | 'running'
  | 'succeeded'
  | 'failed'
  | 'timed_out'
  | 'cancelled'

export interface GroupApplyOutcome {
  virtual_lamp_id: number
  group_id: number
  action: string
  physical_short_address?: number
  reason?: string
}

export interface SceneApplyOutcome {
  virtual_lamp_id: number
  action: string
  physical_short_address?: number
  reason?: string
}

export interface PolicyApplyOutcome {
  short_address: number
  reason?: string
}

export interface RoomFadeOutcome {
  scope: 'virtual_lamp' | 'cluster_channel'
  adapter_id?: number
  id: number
  short_address?: number
  reason?: string
  extended_waits?: boolean
}

export type ApplyOutcome = GroupApplyOutcome | SceneApplyOutcome | PolicyApplyOutcome | RoomFadeOutcome

export interface Operation {
  operation_id: string
  type: string
  status: OperationStatus | string
  error?: { code: string; message?: string }
  result?: {
    programmed?: GroupApplyOutcome[]
    skipped?: ApplyOutcome[]
    failed?: ApplyOutcome[]
    programmed_total?: number
    skipped_total?: number
    failed_total?: number
    written?: (SceneApplyOutcome | PolicyApplyOutcome | RoomFadeOutcome)[]
    updated?: SceneApplyOutcome[]
    cleared?: SceneApplyOutcome[]
    written_total?: number
    updated_total?: number
    cleared_total?: number
    entities_published?: number
    entities_failed?: number
    short_address?: number
    identify_mechanism?: 'blink_recall_max_min' | 'identify_device'
    old_short_address?: number
    new_short_address?: number
    failed_short_address?: number
    replacement_short_address?: number
    restored?: RestoredSlices
    parts?: ClusterLampsPartStage[]
    waiting?: ClusterLampsCell[]
    waiting_total?: number
    node?: number
    outcome?: ClusterRelayOutcome
    status?: number
    error?: string
    message?: string
    cause?: string
  }
  attribute_read_outcomes?: Record<string, string>
}

export interface OperationList {
  operations: string[]
}

export interface OperationAccepted {
  operation_id: string
  type: string
  status: 'accepted'
}

export interface DaliCommandRequest {
  wire_address: number
  command: number
  repeat_count: number
}

export interface DaliLevelRequest {
  wire_address: number
  level: number
}

export interface DaliRawRequest {
  frame: number
  expects_backward?: boolean
}

export interface DaliCommandResponse {
  success: boolean
  backward_frame: number
  error: string | null
  backward_violation?: boolean
  error_code?: string
  message?: string
}

export type ChannelCounters = {
  publish_attempted: number
  publish_queued: number
  ingress_overflow: number
  oversize_rejected: number
  kind_mismatch: number
}

export interface SubscriberCounters {
  delivered: number
  receiver_overflow: number
}

export interface EventSubscriberCounters {
  delivered: number
  receiver_overflow: number
  name: string
}

export interface BusCounters {
  commands: ChannelCounters
  confirmations: ChannelCounters
  events: ChannelCounters
  commands_unrouted: number
  delivery_rejected_dropped: number
  command_subscribers: SubscriberCounters[]
  confirmation_subscribers: SubscriberCounters[]
  event_subscribers: EventSubscriberCounters[]
}

export type DaliWireCounters = {
  transactions_started: number
  transactions_completed: number
  transactions_by_class: [number, number, number, number]
  transaction_reopened: number
  transaction_should_exceedances: number
  transaction_budget_exceeded: number
  transaction_leaks: number
  frames_sent_by_priority: [number, number, number, number, number]
  p1_window_late: number
  bus_releases: number
  bus_acquire_timeout: number
  collisions: number
  foreign_in_window: number
  corrupted_in_window: number
  exchange_retries: number
  retry_exhausted: number
  send_twice_over_transmitter_max: number
  send_twice_split: number
  bus_power_down_active: number
  bus_power_down_entries: number
  system_failure_active: number
  system_failure_entries: number
  wire_ticks_total: number
  wire_ticks_active: number
  wire_ticks_tx: number
  load_permille: number
  load_own_permille: number
}

export type DaliWorkerCounters = {
  invalid_command: number
  execution_failed: number
  confirmation_publish_failed: number
  event_publish_failed: number
  evidence_publish_failed: number
  event_publish_retried: number
  event_publish_backoff_ms: number
  target_state_superseded: number
  read_attributes_contended_aborts: number
  read_attributes_transport_aborts: number
  read_attributes_preempted: number
  write_attributes_preempted: number
  read_attributes_device_absent: number
  read_attributes_sequence_incomplete: number
  discovery_device_type_degraded: number
  bus_health_probe_failed: number
  memory_bank_short_reads: number
  input_scans_completed: number
  input_devices_addressed: number
  input_config_rejected: number
  tx_suppressed_passive: number
  ignored_commands: number
}

export type SnifferTranslatorCounters = {
  observed_published: number
  unknown_seen: number
  special_tracked: number
  dt8_staged: number
  backward_ignored: number
  publish_failed: number
  input_events_typed: number
  input_events_generic: number
  input_events_ambiguous_scheme: number
  input_lifecycle: number
  fact_publish_retried: number
  bus_unit_reports: number
}

export type RulesWorkerCounters = {
  commits_applied: number
  commits_rejected: number
  enable_toggles: number
  hydrate_failed: number
  persist_failed: number
  ignored_commands: number
  effects_published: number
  effects_ingress_rejected: number
  effects_skipped_dark: number
  log_lines: number
  activations_published: number
}

export type ProjectorCounters = {
  runtime_updates_published: number
  runtime_updates_retried: number
  group_expansions: number
  scene_expansions: number
  broadcast_expansions: number
  coalesced_observed: number
  skipped_unknown_observed: number
  skipped_unbound: number
  publish_failed: number
  ignored_events: number
}

export type PersistenceCounters = {
  flush_success_total: number
  flush_error_total: number
  no_space_total: number
  hydrate_loaded_total: number
  hydrate_default_total: number
  hydrate_error_total: number
  unread_slices: number
}

export type PhySnifferCounters = {
  frames: number
  backward8: number
  forward16: number
  forward24: number
  forward32: number
  decode_failed: number
  unsupported_len: number
  dropped: number
  answer_table_torn: number
  answer_decode_overrun: number
}

export type HclSchedulerCounters = {
  ticks: number
  ticks_time_unsynced: number
  commands_published: number
  commands_dropped_cap: number
  command_timeouts: number
  command_failures: number
  ingress_rejections: number
  overrides_started: number
  overrides_cleared: number
  overrides_reset: number
  ignored_commands: number
  ignored_events: number
}

export type PollerCounters = {
  cycles_total: number
  reads_published: number
  reads_completed: number
  reads_failed: number
  reads_preempted: number
  outstanding_expired: number
  skipped_inbox_full: number
  duty_deferred: number
  interactive_deferred: number
  reads_absent: number
  targets_excluded: number
  window_deferred: number
  device_cooldowns: number
  health_probes_published: number
  health_probes_invalid: number
  health_probes_clear: number
  health_probes_one_failure: number
  health_probes_several_failures: number
  health_probes_expired: number
  health_probes_power_failure: number
  sweeps: number
  sweep_reads: number
  ignored_events: number
}

export type WebSocketCounters = {
  clients: number
  events_sent_total: number
  events_dropped_total: number
  events_coalesced_total: number
  state_pause_ms: number
  state_oldest_peak_ms: number
  inbox_overflow_total: number
  upgrades_rejected_total: number
  sniffer_records_total: number
  sniffer_dropped_total: number
  logs_lines_total: number
  logs_dropped_total: number
}

export type ConfirmationBridgeCounters = {
  unmatched: number
}

export type RegistryCounters = {
  runtime_updates_superseded: number
  config_write_signal_publish_failed: number
  ignored_events: number
}

export type ApplyOrchestratorCounters = {
  runs_started: number
  cells_published: number
  skips_published: number
  cell_retries: number
  outcome_timeouts: number
  ingress_backoffs: number
  runs_aborted: number
  terminal_signal_publish_failed: number
  ignored_commands: number
}

export type OperationTrackerCounters = {
  pending_outcomes_expired: number
  ignored_commands: number
  ignored_events: number
}

export type MqttBridgeCounters = {
  connected: boolean
  connects_total: number
  publish_failures_total: number
  commands_received_total: number
  commands_dropped_total: number
  commands_unroutable_total: number
  commands_ingress_rejected_total: number
  discovery_published_total: number
  discovery_failed_total: number
  terminal_event_publish_failed_total: number
  terminal_event_publish_retried_total: number
  bus_discarded_total: number
  bus_coalesced_total: number
  bus_backlog_peak: number
  state_pause_ms: number
  state_oldest_peak_ms: number
  rule_publishes_dropped_total: number
}

export interface Diagnostics {
  uptime_ms: number
  bus: BusCounters
  confirmation_bridge: ConfirmationBridgeCounters
  dali_worker: DaliWorkerCounters
  dali_wire: DaliWireCounters
  sniffer_translator: SnifferTranslatorCounters
  projector: ProjectorCounters
  rules: RulesWorkerCounters
  apply_orchestrator: ApplyOrchestratorCounters
  operations: OperationTrackerCounters
  registry: RegistryCounters
  persistence: PersistenceCounters
  phy_sniffer: PhySnifferCounters
  hcl: HclSchedulerCounters
  poller: PollerCounters
  websocket: WebSocketCounters
  mqtt: MqttBridgeCounters
}

export type StatsCpu = {
  core0_permille: number
  core1_permille: number
  core0_peak_permille: number
  core1_peak_permille: number
}

export type StatsController = {
  uptime_ms: number
  free_heap_bytes: number | null
  internal_free_bytes: number | null
  internal_largest_block_bytes: number | null
  internal_min_free_bytes: number | null
  internal_total_bytes: number | null
  internal_allocated_blocks: number | null
  rust_internal_live_bytes: number | null
  rust_internal_peak_bytes: number | null
  rust_psram_live_bytes: number | null
  rust_psram_peak_bytes: number | null
  cpu: StatsCpu | null
}

export type StatsBus = {
  commands_published_total: number
  events_published_total: number
  commands_ingress_overflow_total: number
  confirmation_timeouts_total: number
}

export type StatsDali = {
  commands_executed_total: number
  errors_total: number
  target_state_superseded_total: number
  wire_load_permille: number
  wire_load_own_permille: number
  collision_restarts_total: number
  foreign_frames_total: number
  foreign_verbs_projected_total: number
  foreign_dimming_unprojected_total: number
  foreign_scene_writes_total: number
  foreign_unaddressed_ignored_total: number
  backward_undecodable_total: number
  backward_frame_size_total: number
  backward_incomplete_total: number
  backward_early_rejected_total: number
  backward_late_rejected_total: number
  backward_multi_answer_total: number
  backward_resolved_late_total: number
  console_log_dropped_total: number
  console_log_busy_total: number
  console_log_truncated_total: number
  console_log_unavailable_total: number
  console_uart_errors_total: number
  isr_ticks_deficit_raw_total: number
  isr_ticks_surplus_raw_total: number
  isr_ticks_lost_total: number
  isr_ticks_extra_total: number
  isr_late_ticks_total: number
  isr_max_gap_us: number
  answer_staged_total: number
  answer_over_backward_total: number
  answer_table_behind_total: number
  answer_table_publish_max_ticks: number
  sniff_poll_late_total: number
  sniff_poll_gap_max_us: number
  persist_flush_total: number
  persist_flush_slow_total: number
  persist_flush_ms_total: number
  persist_flush_max_ms: number
  persist_gate_waits_total: number
  persist_gate_timeouts_total: number
  readback_groups_corrected_total: number
  readback_colour_features_corrected_total: number
  readback_extended_fade_corrected_total: number
  program_repairs_total: number
}

export type StatsOperations = {
  running: number
  succeeded_total: number
  failed_total: number
  timed_out_total: number
  cancelled_total: number
}

export type StatsWebSocket = {
  clients: number
  events_sent_total: number
  events_dropped_total: number
  send_failures_total: number
}

export type StatsMqtt = {
  connected: boolean
  publishes_total: number
  publish_failures_total: number
  rule_messages_total: number
  rule_messages_coalesced_total: number
  rule_messages_lost_total: number
  subscriptions_refused_total: number
  own_topics_refused_total: number
  cluster_commands_refused_total: number
}

export type StatsRules = {
  activations_total: number
  activations_dry: number
  suppressed_cooldown: number
  suppressed_disabled: number
  conditions_rejected: number
  partial_outcomes: number
  chain_depth_exceeded: number
  effects_emitted: number
  actions_failed: number
  effects_unbound: number
  cluster_commands_published: number
  hcl_switches_coalesced: number
  continuations_scheduled: number
  continuations_fired: number
  continuations_dropped: number
  continuations_pending: number
  timers_active: number
  ticks_time_unsynced: number
  rules_loaded: number
  vars_in_use: number
  latency_p50_ms: number
  latency_p95_ms: number
  latency_max_ms: number
  stats: StatsRuleCount[]
}

export type StatsRuleCount = {
  name: string
  count: number
}

export type StatsInput = {
  frames24_rx: number
  events_typed: number
  events_generic: number
  events_typed_from_registry: number
  events_ambiguous_scheme: number
  events_unattributed: number
  lifecycle_events: number
  scans_completed: number
  devices_addressed: number
  config_rejected: number
  addresses_contended: number
  presence_reprobed: number
  readbacks_applied: number
}

export type StatsNetwork = {
  rx_packets_total: number
  tx_packets_total: number
  rx_dropped_total: number
  tx_dropped_total: number
  rx_ring_overruns_total: number
  rx_fifo_overflows_total: number
  link_up_events_total: number
}

export interface StatsReportPayload {
  controller: StatsController
  bus: StatsBus
  dali: StatsDali
  operations: StatsOperations
  websocket: StatsWebSocket
  mqtt: StatsMqtt
  input: StatsInput
  hcl: StatsHcl
  rules: StatsRules
  cluster: StatsCluster
  network: StatsNetwork | null
}

export type StatsHcl = {
  ticks_cut_total: number
}

export type StatsBusBusyCauses = {
  rejected_total: number
  voided_total: number
  acquire_deadline_total: number
  power_down_total: number
}

export type StatsRunAbortCauses = {
  ended_total: number
  deadline_total: number
  closed_total: number
}

export type StatsOperationFailureCauses = {
  undelivered_total: number
  reported_total: number
}

export type StatsProbeEndingCauses = {
  refused_total: number
  no_verdict_total: number
}

export type StatsIgnoredEventCauses = {
  nothing_to_project_total: number
  unresolved_total: number
}

export type StatsCrossedCommandCauses = {
  overtaken_total: number
  run_again_total: number
}

export type StatsMqttCommandCauses = {
  retained_total: number
}

export interface StatsCauses {
  dali_bus_busy: StatsBusBusyCauses
  apply_runs_aborted: StatsRunAbortCauses
  operations_failed: StatsOperationFailureCauses
  health_probes: StatsProbeEndingCauses
  projector_ignored: StatsIgnoredEventCauses
  cluster_commands_crossed: StatsCrossedCommandCauses
  mqtt_commands: StatsMqttCommandCauses
}

export type StatsCluster = {
  datagrams_sent_total: number
  send_failures_total: number
  bind_failures_total: number
  datagrams_received_total: number
  receive_failures_total: number
  own_frames_dropped_total: number
  other_cluster_frames_total: number
  unknown_version_frames_total: number
  rejected_frames_total: number
  duplicates_total: number
  stale_link_frames_total: number
  sequence_gaps_total: number
  withheld_standby_total: number
  boards_evicted_total: number
  info_sets_sent_total: number
  info_sets_taken_total: number
  info_sets_abandoned_total: number
  info_pages_ignored_total: number
  info_pages_stale_total: number
  info_elements_skipped_total: number
  commands_sent_total: number
  commands_delayed_total: number
  commands_superseded_total: number
  relative_verbs_dropped_total: number
  commands_received_total: number
  commands_executed_total: number
  commands_rejected_total: number
  commands_dropped_not_member_total: number
  commands_dropped_duplicate_total: number
  commands_dropped_not_running_total: number
  commands_dropped_unsupported_total: number
  commands_dropped_no_part_total: number
  commands_dropped_accept_off_total: number
  commands_dropped_not_wire_owner_total: number
  commands_dropped_executed_on_wire_total: number
  commands_forwarded_total: number
  forwards_skipped_cluster_origin_total: number
  forwards_skipped_source_off_total: number
  forwards_skipped_not_sent_total: number
  forwards_skipped_wire_total: number
  foreign_forwarded_total: number
  foreign_held_total: number
  foreign_cancelled_total: number
  foreign_hold_full_total: number
  wire_notes_sent_total: number
  wire_notes_taken_total: number
  copies_stored_total: number
  records_taken_back_total: number
  input_events_sent_total: number
  input_events_received_total: number
  input_events_unaddressed_total: number
  input_events_unsent_total: number
  input_events_dropped_total: number
  lamp_commands_dropped_not_shared_total: number
  lamp_commands_refused_total: number
  relays_sent_total: number
  relays_refused_total: number
  relays_unreachable_total: number
  relays_unknown_open: number
}

export type InputDeviceSummary = {
  adapter_id: number
  short_address: number
  product: 'db4b' | null
  link: ButtonLink | null
  name: string | null
  present: boolean
  instance_count: number
  first_instance_type: number | null
  ha_expose: boolean
  ha_device: HaDevice
  last_seen_ms: number | null
  last_event_at_ms: number | null
}

export type InputDeviceList = {
  now_ms: number
  input_devices: InputDeviceSummary[]
}

export type ButtonPortMode = 'four_keys' | 'encoder_and_two_keys' | 'encoder_with_push_and_key'

export type ButtonLink = 'present' | 'not_answering' | 'paused' | 'unknown'

export type ButtonPause = 'standby' | 'quiescent_mode' | 'adapter_disabled' | 'bus_job'

export type ButtonPresence = {
  link: ButtonLink | null
  paused_by: ButtonPause | null
  fallback_armed: boolean | null
  controllers_group: number | null
}

export type InputButtonIdentity = {
  gtin: string | null
  firmware: string | null
  serial: string
  hardware: string | null
}

export type InputButton = {
  identity: InputButtonIdentity
  port_mode: ButtonPortMode | null
  generation: number
  changed_elsewhere: boolean
  presence: ButtonPresence
}

export type ButtonPackage = {
  id: string
  version: string
  image_bytes: number
  gtin: string
  hardware_from: string
  hardware_to: string
}

export type ButtonUpdateState =
  | 'waiting'
  | 'receiving'
  | 'left_the_transfer'
  | 'not_answering'
  | 'restarting'
  | 'trying'
  | 'updated'
  | 'went_back'
  | 'no_answer'
  | 'refused'
  | 'incomplete'
  | 'cancelled'
  | 'interrupted'
  | 'verdict_unknown'
  | 'replaced'
  | 'up_to_date'
  | 'not_started'

export type ButtonParticipant = {
  short_address: number
  from_version: string | null
  state: ButtonUpdateState
}

export type ButtonUpdate = {
  operation_id: string
  adapter_id: number
  version: string
  phase: 'sending' | 'trying' | 'completed' | 'cancelled' | 'interrupted'
  percent: number
  seconds_left: number | null
  participants: ButtonParticipant[]
}

export type ButtonFirmware = { package: ButtonPackage | null; update: ButtonUpdate | null }

export type ButtonCandidate = {
  adapter_id: number
  short_address: number
  serial: string
  firmware_version: string | null
  obstacle: string | null
  in_update: boolean
}

export type ChosenButton = { short_address: number; serial: string }

export type ButtonTarget = { scope: 'short' | 'group' | 'broadcast'; address?: number }

export type ButtonCondition =
  | { kind: 'always' }
  | { kind: 'remembered' }
  | { kind: 'lamp'; target: ButtonTarget }

export type ButtonStep = {
  command: string
  target?: ButtonTarget
  level?: number
  scene?: number
  mirek?: number
  rgb?: [number, number, number]
  pause_ms?: number
  frame?: string
  twice?: boolean
}

export type ButtonDeed = {
  repeats: boolean
  condition: ButtonCondition
  lit: ButtonStep[]
  dark: ButtonStep[]
  back?: ButtonDeed
}

export type ButtonAction = ButtonDeed & {
  instance: number
  gesture: string
}

export type ButtonRecord = {
  port_mode: ButtonPortMode | null
  indicators_fitted: boolean
  controllers_group: number | null
  encoder_reversed: boolean
  transitions_per_detent: number
  actions: ButtonAction[]
}

export type ButtonMode = 'events_only' | 'spare' | 'autonomous'

export type ButtonSettings = {
  generation: number | null
  read_at_ms: number | null
  settings: ButtonRecord | null
  mode: ButtonMode | null
}

export type ButtonCounters = {
  received: { frames: number; commands: number; queries: number }
  sent: { frames: number; answers: number; events: number; commands: number; queries: number }
  trouble: { lost: number; repeated: number; collisions: number; yielded: number }
  discarded: { events: number; actions: number }
  controller: { answers: number; silences: number }
  actions_executed: number
}

export type ButtonStatistics = {
  read_at_ms: number | null
  supported: boolean | null
  counted_s: number | null
  counting_since_ms: number | null
  counters: ButtonCounters | null
}

export type KeyTarget =
  | { scope: 'virtual_lamp' | 'group'; adapter_id: number; id: number }
  | { scope: 'broadcast'; adapter_id: number }
  | { scope: 'cluster_channel'; id: number }

export type RoomTarget = Exclude<KeyTarget, { scope: 'broadcast' }>

export type LightSource = RoomTarget | { scope: 'room'; id: number }

export type LinkTime = 'always' | 'after_sunset' | 'at_night'

export interface RoomLink {
  source: LightSource
  when: LinkTime
  trouble?: 'missing' | 'cannot_lead' | null
}

export interface ComesOnWith {
  own: boolean
  others: RoomLink[]
}

export interface RoomRow {
  target: RoomTarget
  usual: number | null
  usual_by_hcl: boolean
  night: number | null
  pause_ms: number | null
  nightlight: boolean
  comes_on_with: ComesOnWith
}

export interface HclSays {
  schedule_id: string
  level: number | null
}

export interface RoomLampElsewhere {
  adapter_id: number
  id: number
  room_id: number
}

export type RoomRowRead = RoomRow & { missing: boolean; elsewhere: RoomLampElsewhere[]; hcl_says: HclSays[]; hcl_leads_all: boolean }

export interface NightHours {
  not_before: string
  at_latest: string
  until_weekday: string
  until_weekend: string
}

export interface KeyAddress {
  adapter_id: number
  short_address: number
  instance: number
  gesture: string
}

export type NightKey = KeyAddress & { missing?: boolean }

export interface NightSettings extends NightHours {
  revision: number
  dark_minutes: number
  quiet_minutes: number
  asks_lamps: boolean
}

export type NightCause = 'dark' | 'late' | 'restart' | 'key' | 'screen' | 'rule' | 'home_assistant' | 'other_controller'

export interface NightTurned {
  at: string | null
  by: NightCause
  key?: KeyAddress
}

export interface NightScope {
  begun: NightTurned | null
  until: string | null
  dark_since: string | null
  comes_at: string | null
  latest_at: string | null
  usual_until_evening: boolean
}

export type RoomNight = NightScope & { room_id: number }

export type NightWhere = { scope: 'house' } | { scope: 'rooms'; room_ids: number[] }

export interface Night {
  clock_is_set: boolean
  everywhere: boolean
  everybody_left: boolean
  rooms: number[]
  settings: NightSettings
  house: NightScope
  house_ended: NightTurned | null
  by_room: RoomNight[]
  keys: RoomKey[]
}

export type NightBegins =
  | { begins: 'with_the_house' }
  | { begins: 'by_itself'; key: NightKey | null; hours: NightHours | null; dark_minutes: number | null; takes_along: number[] }

export interface Room {
  id: number
  revision: number
  name: string
  off_order: 'reversed' | 'same'
  pause_ms: number
  night: NightBegins
  sensors: RoomSensor[]
  by_sensor: BySensor
  rows: RoomRowRead[]
  only_colour_from: string[]
  keys: RoomKey[]
}

export type HeardFromSensor = 'unknown' | 'somebody' | 'nobody'

type MqttSensor = { source: 'mqtt'; topic: string; key: string | null; somebody: string; nobody: string | null }
type DaliSensor = { source: 'dali'; adapter_id: number; short_address: number; instance: number }

export type RoomSensorAsked = MqttSensor | DaliSensor

export type SensorTrouble = 'neither_word' | 'no_such_key' | 'too_long'

export type RoomSensor = { state: HeardFromSensor } & ((MqttSensor & { said: string | null; trouble: SensorTrouble | null }) | DaliSensor)

export type UsualBySensor = 'after_sunset' | 'always' | 'leave_to_key'
export type NightBySensor = 'always' | 'leave_to_key'

export interface BySensor {
  usual: UsualBySensor
  night: NightBySensor
  usual_hold_s: number
  night_hold_s: number
  half_light_s: number
}

export type RoomVerb = 'toggle' | 'on' | 'off' | 'usual_on' | 'dim' | 'dim_up' | 'dim_down' | 'good_night' | 'good_morning'

export type RoomKey = KeyAddress & { verb: RoomVerb; button_copy: 'current' | 'older' | 'missing' | null }

export type RoomBody = Omit<Room, 'id' | 'rows' | 'keys' | 'only_colour_from' | 'sensors' | 'by_sensor'> & { rows: RoomRow[]; sensors: RoomSensorAsked[]; by_sensor?: BySensor }

export interface LampFade {
  adapter_id: number
  id: number
  short_address: number | null
  fade_time_ms: number | null
  extended_fade_time_ms: number | null
  has_extended_fade_time: boolean | null
  fade_rate: number | null
}

export interface RoomFade {
  lamps: LampFade[]
  channels: number[]
}

export type RoomFadeRequest = Pick<WriteAttributesRequest, 'fade_time_ms' | 'extended_fade_time_ms' | 'fade_rate'>

export type MasterTarget = LightSource | { scope: 'master_switch'; id: number }

export type MasterOff = { kind: 'off' } | { kind: 'night_light_first'; seconds: number } | { kind: 'leave_alone' }

export type MasterOn = { kind: 'by_the_table' } | { kind: 'as_it_was' } | { kind: 'at_level'; level: number } | { kind: 'leave_alone' }

export interface MasterRow {
  target: MasterTarget
  off: MasterOff
  on: MasterOn
  pause_ms: number | null
  missing: boolean
}

export type MasterNight = 'nowhere' | 'its_rooms' | 'whole_house'

export interface MasterSwitch {
  id: number
  revision: number
  name: string
  pause_ms: number
  night: MasterNight
  rows: MasterRow[]
  part_of: number[]
  keys: RoomKey[]
}

export type MasterBody = Pick<MasterSwitch, 'name' | 'pause_ms' | 'night'> & { revision?: number; rows: Omit<MasterRow, 'missing'>[] }

export interface MasterList {
  limits: { master_switches: number; rows: number; rows_of_all: number }
  diagnostic: RoomList['diagnostic']
  master_switches: MasterSwitch[]
}

export interface RoomList {
  limits: { rooms: number; rows: number; mqtt_sensors: number; links: number }
  diagnostic: 'unreadable' | 'damaged' | 'newer_version' | null
  rooms: Room[]
}

export type KeyStep = {
  command: string
  target?: KeyTarget
  level?: number
  scene?: number
  kelvin?: number
  rgb?: [number, number, number]
  pause_ms?: number
}

export type KeyAction =
  | { kind: 'toggle'; targets: KeyTarget[]; level: number | null }
  | { kind: 'on'; targets: KeyTarget[]; level: number }
  | { kind: 'off' | 'dim'; targets: KeyTarget[] }
  | { kind: 'scene'; targets: KeyTarget[]; scene: number }
  | { kind: 'temperature'; targets: KeyTarget[]; kelvin: number; level: number | null }
  | { kind: 'colour'; targets: KeyTarget[]; rgb: [number, number, number]; level: number | null }
  | { kind: 'on_then_off'; targets: KeyTarget[]; level: number | null; seconds: number }
  | { kind: 'night'; targets: KeyTarget[]; level: number | null; night_level: number; from: string; to: string }
  | { kind: 'next_scene'; targets: KeyTarget[]; scenes: number[] }
  | { kind: 'commands'; depends_on: KeyTarget | null; lit: KeyStep[]; dark: KeyStep[]; repeats: boolean }
  | { kind: 'all_off' }
  | { kind: 'turn_brightness' | 'turn_colour'; targets: KeyTarget[] }
  | { kind: 'turn_temperature'; targets: KeyTarget[]; from_kelvin: number; to_kelvin: number }

export type WithoutController = {
  same: boolean
  simpler: boolean
  outdated: boolean
  unknown_lamp: boolean
  action: ButtonDeed | null
}

export type KeyRoom = { room_id: number | null; verb: RoomVerb }

export type KeyMaster = { master_id: number; verb: RoomVerb }

export type KeyRow = {
  instance: number
  gesture: string
  action: KeyAction | null
  room: KeyRoom | null
  master: KeyMaster | null
  events_ready: boolean
  without_controller: WithoutController | null
  rules: string[]
}

export type KeyDetail = KeyRow & { rule_text: string | null }

export type KeyIndicatorMode = 'none' | 'light' | 'own'

export type KeyIndicatorBody = { mode: KeyIndicatorMode; gesture?: string; channel?: number }

export type KeyIndicator = { instance: number; mode: KeyIndicatorMode; gesture: string; channel?: number; lit: boolean | null }

export type KeySaveBody = {
  action?: KeyAction | null
  room?: KeyRoom
  master?: KeyMaster
  replace?: boolean
  without_controller?: { same: boolean; action?: ButtonDeed | null }
}

export type ReadValue<T> = { value: T | null; read_at_ms: number | null }

export type InputInstance = {
  instance_number: number
  instance_type: number | null
  instance_type_name: string | null
  instance_status: number | null
  resolution: number | null
  event_scheme: ReadValue<number>
  event_scheme_confirmed: boolean
  event_filter: ReadValue<number[]>
  event_priority: ReadValue<number>
  instance_groups: ReadValue<number | null>[]
  timers: ReadValue<number>[]
  manual_config_active: boolean | null
  manual_config: {
    instance_103: number | null
    instance_3xx: number | null
    feature: number | null
    read_at_ms: number | null
  }
  feedback: {
    probed: boolean
    present: boolean
    opcode_map: 'diia_corrected' | 'ed1' | null
    capability: number | null
    colour_capability: number | null
    timing: number | null
    active_brightness: number | null
    active_colour: number | null
    inactive_brightness: number | null
    inactive_colour: number | null
  }
  runtime: {
    last_event: string | null
    last_event_info: number | null
    last_event_at_ms: number | null
    event_count: number
    input_value: number | null
  }
}

export type InputDeviceDetail = InputDeviceSummary & {
  notes: string | null
  device_capabilities: number | null
  device_status: number | null
  version_number: number | null
  now_ms: number
  nvm_settling_until_ms: number | null
  manual_config_changed_at_ms: number | null
  manual_config: { device: number | null; feature: number | null; read_at_ms: number | null }
  redundancy_peer: boolean
  instances: InputInstance[]
}

export interface PollerSettings {
  enabled: boolean
  interval_ms: number
  attribute_groups_default: AttributeGroup[]
  include_dt8_color: boolean
  include_energy: boolean
  include_diagnostics: boolean
  skip_unbound_virtual_lamps: boolean
  power_cycle_watch: boolean
  button_watch: boolean
}

export type DisplayPage = 'summary' | 'network' | 'bus' | 'activity'

export interface DisplaySettings {
  enabled: boolean
  i2c_address: number
  rotation_deg: number
  screensaver_timeout_s: number
  pages: DisplayPage[]
}

export interface ControllerTime {
  synced: boolean
  unix_ms: number | null
  source: 'unset' | 'manual' | 'sntp'
  timezone: string
  local_minutes: number | null
  utc_offset_minutes: number | null
}

export interface ControllerTimePut {
  unix_ms?: number
  timezone?: string
}

export type HclAlgorithm = 'stepped' | 'interpolated'
export type HclTimeRef = 'absolute' | 'sunrise' | 'sunset'
export type HclLevelMode = 'none' | 'absolute' | 'last_active'
export type Weekday = 'mon' | 'tue' | 'wed' | 'thu' | 'fri' | 'sat' | 'sun'

export interface HclLocation {
  latitude_deg: number
  longitude_deg: number
}

export interface HclTarget {
  adapter_id: number
  scope: 'group' | 'broadcast'
  group_ids?: number[]
}

export interface HclSchedulePoint {
  time_ref: HclTimeRef
  offset_minutes: number
  level_mode: HclLevelMode
  level: number | null
  color_temperature_kelvin: number | null
}

export interface HclSchedule {
  schedule_id: string
  enabled: boolean
  algorithm: HclAlgorithm
  active_days: Weekday[]
  location: HclLocation | null
  targets: HclTarget[]
  points: HclSchedulePoint[]
}

export interface HclScheduleList {
  schedules: HclSchedule[]
}

export interface HclOverrideTarget {
  adapter_id: number
  scope: 'group' | 'broadcast'
  group_id?: number
}

export interface HclOverride {
  suspended: boolean
  targets: HclOverrideTarget[]
  since_local_minutes?: number
}

export interface HomeAssistantSettings {
  enabled: boolean
  broker_host: string
  broker_port: number
  broker_username: string
  broker_password_set: boolean
  broker_url_view: string
  discovery_prefix: string
  state_topic_prefix: string
  controller_id: string
  publish_qos: number
  retain_state: boolean
  retain_discovery: boolean
  expose_input_devices: boolean
  show_cluster: boolean
  new_entities_ha_device: HaDevice
  cluster_device: string | null
}

export interface HomeAssistantSettingsPatch
  extends Partial<Omit<HomeAssistantSettings, 'broker_password_set' | 'broker_url_view' | 'cluster_device'>> {
  broker_password?: string
}

export interface RulesDocument {
  lang_id: number
  revision: number
  diagnostic: string | null
  rule_count: number
  source: string
}

export type RuleOutcome = 'ok' | 'partial' | 'failed' | 'refused'

export interface RuleRuntime {
  fire_count: number
  last_fired_at_ms: number | null
  last_latency_ms: number | null
  last_outcome: RuleOutcome | null
  last_error: string | null
}

export interface RuleJson {
  name: string
  enabled: boolean
  cooldown_ms: number
  hold_hcl: boolean
  triggers: unknown[]
  conditions: unknown[]
  actions: unknown[]
  runtime: RuleRuntime
}

export interface RulesJsonProjection {
  lang_id: number
  blocks: unknown[]
  rules: RuleJson[]
}

export interface RulesDocumentJson {
  lang_id: number
  revision: number
  diagnostic: string | null
  rules: RulesJsonProjection | null
}

export interface RuleParseSummary {
  name: string
  enabled: boolean
}

export interface RulesParseOk {
  ok: true
  rules: RuleParseSummary[]
}

export interface RulesParseError {
  error: 'parse_error'
  line: number
  column: number
  message: string
}

export type RulesParseResult = RulesParseOk | RulesParseError

export interface RulePatched {
  name: string
  enabled: boolean
}

export interface FirmwareState {
  running_slot: string
  ota_capable: boolean
  pending_verify: boolean
  update: FirmwareUpdate
}

export interface FirmwareUpdate {
  state: 'idle' | 'downloading' | 'finishing' | 'ready_to_reboot' | 'failed'
  url: string
  downloaded_bytes: number
  total_bytes: number
  percent: number | null
  error: string | null
}
