use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ChannelKind {
    Commands = 0,
    Confirmations = 1,
    Events = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum MessageKind {
    Command = 0,
    Confirmation = 1,
    Event = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DeliveryStatus {
    Ok = 0,
    DeliveryRejected = 1,
    ExecutionFailed = 2,
    TimedOut = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum Origin {
    Api = 0,
    Mqtt = 1,
    Hcl = 2,
    Cluster = 3,
    AdapterProxy = 4,
    Sniffer = 5,
    Poller = 6,
    Registry = 7,
    #[default]
    Internal = 8,
    Rules = 9,
    ClusterHcl = 10,
    Rooms = 11,
}

impl Origin {
    pub const fn is_background(self) -> bool {
        matches!(self, Self::Poller)
    }
}

// IEC 62386-103 §9.5.1
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceCommandScope {
    Broadcast,
    Unaddressed,
    Short(u8),
}

// IEC 62386-103 Table 17
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BusUnitNvmRow {
    pub short_address: Option<u8>,
    pub random_address: u32,
    pub device_groups: u32,
    pub operating_mode: u8,
    pub power_cycle_notification: bool,
    pub application_active: bool,
}

impl BusUnitNvmRow {
    pub const WIDEST: Self = Self {
        short_address: Some(u8::MAX),
        random_address: u32::MAX,
        device_groups: u32::MAX,
        operating_mode: u8::MAX,
        power_cycle_notification: true,
        application_active: true,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DaliTargetScope {
    VirtualLamp = 0,
    Short = 1,
    Group = 2,
    Broadcast = 3,
    AddressRange = 4,
}

impl DaliTargetScope {
    #[must_use]
    pub const fn names_one_lamp(self) -> bool {
        matches!(self, Self::Short | Self::VirtualLamp)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum LevelSource {
    Told = 0,
    Table = 1,
    EachLampItsOwn = 2,
    OutsideTheRooms = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ConfigWriteResource {
    GroupMatrix = 0,
    SceneMatrix = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DiscoveryMode {
    ScanKnownShortAddresses = 0,
    CommissionUnaddressed = 1,
    RefreshKnown = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DaliAttributeGroup {
    RuntimeStatus = 0,
    Common102 = 1,
    Dt8Color = 2,
    Dt6Led = 3,
    Groups = 4,
    Scenes = 5,
    Extended = 6,
    SceneColours = 7,
    Dt7Switching = 8,
}

impl DaliAttributeGroup {
    pub const ALL: [Self; 9] = [
        Self::RuntimeStatus,
        Self::Common102,
        Self::Dt8Color,
        Self::Dt6Led,
        Self::Groups,
        Self::Scenes,
        Self::Extended,
        Self::SceneColours,
        Self::Dt7Switching,
    ];

    pub const fn mask_bit(self) -> u16 {
        1 << (self as u8)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RuntimeStatus => "runtime_status",
            Self::Common102 => "common_102",
            Self::Dt8Color => "dt8_color",
            Self::Dt6Led => "dt6_led",
            Self::Groups => "groups",
            Self::Scenes => "scenes",
            Self::Extended => "extended",
            Self::SceneColours => "scene_colours",
            Self::Dt7Switching => "dt7_switching",
        }
    }

    pub const fn polled(self) -> bool {
        !matches!(self, Self::SceneColours)
    }

    pub const fn polled_mask(mask: u16) -> u16 {
        mask & !Self::SceneColours.mask_bit()
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.as_str() == s)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DisplayPage {
    #[default]
    Summary = 0,
    Network = 1,
    Bus = 2,
    Activity = 3,
}

impl DisplayPage {
    pub const ALL: [Self; 4] = [Self::Summary, Self::Network, Self::Bus, Self::Activity];

    pub const ALL_MASK: u8 = (1 << Self::ALL.len()) - 1;

    pub const fn mask_bit(self) -> u8 {
        1 << (self as u8)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Network => "network",
            Self::Bus => "bus",
            Self::Activity => "activity",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }

    pub fn in_mask(mask: u8) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(move |p| mask & p.mask_bit() != 0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum MemoryBankReadPreset {
    #[default]
    None = 0,
    Identity = 1,
    Profile = 2,
    All = 3,
    Power = 4,
    Energy = 5,
    Diagnostics = 6,
    LuminaireData = 7,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum AttributeGroupReadOutcome {
    #[default]
    NotRequested = 0,
    Success = 1,
    ContendedAbort = 2,
    TransportAbort = 3,
    NotAttempted = 4,
    Preempted = 5,
    DeviceAbsent = 6,
    SequenceIncomplete = 7,
}

impl AttributeGroupReadOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            AttributeGroupReadOutcome::NotRequested => "not_requested",
            AttributeGroupReadOutcome::Success => "success",
            AttributeGroupReadOutcome::ContendedAbort => "contended_abort",
            AttributeGroupReadOutcome::TransportAbort => "transport_abort",
            AttributeGroupReadOutcome::NotAttempted => "not_attempted",
            AttributeGroupReadOutcome::Preempted => "preempted",
            AttributeGroupReadOutcome::DeviceAbsent => "device_absent",
            AttributeGroupReadOutcome::SequenceIncomplete => "sequence_incomplete",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum OperationType {
    Discovery = 0,
    AttributeRead = 1,
    MemoryBankRead = 2,
    GroupApply = 3,
    SceneApply = 4,
    HaDiscoveryPublish = 5,
    CommissioningIdentify = 6,
    CommissioningAddressChange = 7,
    CommissioningReplaceDevice = 8,
    AttributeWrite = 9,
    ConfigWrite = 10,
    FirmwareUpdate = 11,
    PolicyApply = 12,
    ClusterRelay = 13,
    ClusterLamps = 14,
    ButtonFirmwareUpdate = 15,
    RoomFade = 16,
}

impl OperationType {
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::ConfigWrite => "config_write",
            Self::FirmwareUpdate => "firmware_update",
            Self::Discovery => "discovery",
            Self::AttributeRead => "attribute_read",
            Self::MemoryBankRead => "memory_bank_read",
            Self::GroupApply => "group_apply",
            Self::SceneApply => "scene_apply",
            Self::HaDiscoveryPublish => "ha_discovery_publish",
            Self::CommissioningIdentify => "commissioning_identify",
            Self::CommissioningAddressChange => "commissioning_address_change",
            Self::CommissioningReplaceDevice => "commissioning_replace_device",
            Self::AttributeWrite => "attribute_write",
            Self::PolicyApply => "policy_apply",
            Self::ClusterRelay => "cluster_relay",
            Self::ClusterLamps => "cluster_lamps",
            Self::ButtonFirmwareUpdate => "button_firmware_update",
            Self::RoomFade => "room_fade",
        }
    }

    pub const fn coalesces_per_resource(self) -> bool {
        !matches!(
            self,
            Self::ConfigWrite
                | Self::AttributeWrite
                | Self::MemoryBankRead
                | Self::GroupApply
                | Self::SceneApply
                | Self::PolicyApply
                | Self::ClusterRelay
                | Self::ClusterLamps
                | Self::ButtonFirmwareUpdate
                | Self::RoomFade
                | Self::CommissioningIdentify
                | Self::CommissioningAddressChange
                | Self::CommissioningReplaceDevice
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum OperationStatus {
    Accepted = 0,
    Running = 1,
    Succeeded = 2,
    Failed = 3,
    TimedOut = 4,
    Cancelled = 5,
}

impl OperationStatus {
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
            Self::Cancelled => "cancelled",
        }
    }

    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::TimedOut | Self::Cancelled
        )
    }

    pub fn from_rest_name(name: &str) -> Option<Self> {
        [
            Self::Accepted,
            Self::Running,
            Self::Succeeded,
            Self::Failed,
            Self::TimedOut,
            Self::Cancelled,
        ]
        .into_iter()
        .find(|status| status.rest_name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum OperationWorkerSignal {
    WorkerStarted = 0,
    WorkerSucceeded = 1,
    WorkerFailed = 2,
    WorkerCancelled = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum LastDapcSource {
    #[default]
    Unknown = 0,
    Sniffer = 1,
    Scene = 2,
    Group = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum RuntimeSource {
    Poller = 0,
    Sniffer = 1,
    Api = 2,
    Mqtt = 3,
    Hcl = 4,
    Cluster = 5,
    AdapterProxy = 6,
    Rules = 7,
    Readback = 8,
    ClusterHcl = 9,
    Rooms = 10,
}

impl RuntimeSource {
    pub fn from_origin(origin: Origin) -> Option<Self> {
        match origin {
            Origin::Api => Some(Self::Api),
            Origin::Mqtt => Some(Self::Mqtt),
            Origin::Hcl => Some(Self::Hcl),
            Origin::Cluster => Some(Self::Cluster),
            Origin::AdapterProxy => Some(Self::AdapterProxy),
            Origin::Sniffer => Some(Self::Sniffer),
            Origin::Poller => Some(Self::Poller),
            Origin::Rules => Some(Self::Rules),
            Origin::ClusterHcl => Some(Self::ClusterHcl),
            Origin::Rooms => Some(Self::Rooms),
            Origin::Registry | Origin::Internal => None,
        }
    }

    pub const fn reads_the_gear(self) -> bool {
        matches!(self, Self::Poller | Self::Readback)
    }

    pub const fn is_hcl(self) -> bool {
        match self {
            Self::Hcl | Self::ClusterHcl => true,
            Self::Poller
            | Self::Sniffer
            | Self::Api
            | Self::Mqtt
            | Self::Cluster
            | Self::AdapterProxy
            | Self::Rules
            | Self::Readback
            | Self::Rooms => false,
        }
    }

    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Poller => "poller",
            Self::Sniffer => "sniffer",
            Self::Api => "api",
            Self::Mqtt => "mqtt",
            Self::Hcl => "hcl",
            Self::Cluster => "cluster",
            Self::AdapterProxy => "adapter_proxy",
            Self::Rules => "rules",
            Self::Readback => "api",
            Self::ClusterHcl => "cluster_hcl",
            Self::Rooms => "rooms",
        }
    }
}

impl LastDapcSource {
    pub const fn rest_name(self) -> Option<&'static str> {
        match self {
            Self::Unknown => None,
            Self::Sniffer => Some("sniffer"),
            Self::Scene => Some("scene"),
            Self::Group => Some("group"),
        }
    }
}

impl PowerState {
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Unknown => "unknown",
        }
    }
}

impl ColorMode {
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Brightness => "brightness",
            Self::Cct => "cct",
            Self::Xy => "xy",
            Self::Rgb => "rgb",
            Self::Rgbwaf => "rgbwaf",
            Self::None | Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum PowerState {
    Off = 0,
    On = 1,
    #[default]
    Unknown = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum DeviceType {
    #[default]
    Unknown = 0,
    Dt0Fluorescent = 1,
    Dt1Emergency = 2,
    Dt2Discharge = 3,
    Dt3LowVoltageHalogen = 4,
    Dt4Incandescent = 5,
    Dt5Dc = 6,
    Dt6Led = 7,
    Dt7Switching = 8,
    Dt8Color = 9,
    Other = 10,
}

impl DeviceType {
    pub const fn dali_code(self) -> Option<u8> {
        match self {
            Self::Dt0Fluorescent => Some(0),
            Self::Dt1Emergency => Some(1),
            Self::Dt2Discharge => Some(2),
            Self::Dt3LowVoltageHalogen => Some(3),
            Self::Dt4Incandescent => Some(4),
            Self::Dt5Dc => Some(5),
            Self::Dt6Led => Some(6),
            Self::Dt7Switching => Some(7),
            Self::Dt8Color => Some(8),
            Self::Unknown | Self::Other => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct DeviceTypeSet(u64);

impl DeviceTypeSet {
    pub const MAX_TYPE: u8 = 63;

    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, device_type: u8) -> bool {
        device_type <= Self::MAX_TYPE && (self.0 >> device_type as u32) & 1 == 1
    }

    pub fn insert(&mut self, device_type: u8) -> bool {
        if device_type > Self::MAX_TYPE {
            return false;
        }
        self.0 |= 1u64 << device_type;
        true
    }

    pub fn iter(self) -> impl Iterator<Item = u8> {
        (0..=Self::MAX_TYPE).filter(move |device_type| self.contains(*device_type))
    }
}

impl FromIterator<u8> for DeviceTypeSet {
    fn from_iter<I: IntoIterator<Item = u8>>(device_types: I) -> Self {
        let mut set = Self::default();
        for device_type in device_types {
            set.insert(device_type);
        }
        set
    }
}

#[cfg(test)]
mod device_type_set_tests {
    use super::{DeviceType, DeviceTypeSet};

    #[test]
    fn bit_n_is_device_type_n_across_the_allocated_space() {
        let mut set = DeviceTypeSet::default();
        for device_type in [0, 6, 8, 23, 52] {
            assert!(set.insert(device_type));
        }
        assert!(set.iter().eq([0, 6, 8, 23, 52]));
        assert_eq!(set.iter().collect::<DeviceTypeSet>(), set);
        assert!(set.contains(52));
        assert!(!set.contains(51));
        assert!(!set.is_empty());
    }

    #[test]
    fn a_code_past_the_mask_is_refused_rather_than_dropped() {
        let mut set = DeviceTypeSet::default();
        assert!(set.insert(63));
        assert!(!set.insert(64));
        assert!(!set.contains(64));
        assert!(set.iter().eq([63]));
    }

    #[test]
    fn the_dali_code_is_not_the_discriminant() {
        assert_eq!(DeviceType::Dt6Led.dali_code(), Some(6));
        assert_eq!(DeviceType::Dt8Color.dali_code(), Some(8));
        assert_eq!(DeviceType::Dt0Fluorescent.dali_code(), Some(0));
        assert_eq!(DeviceType::Unknown.dali_code(), None);
        assert_eq!(DeviceType::Other.dali_code(), None);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ColorFamily {
    #[default]
    None = 0,
    Xy = 1,
    Channels = 2,
    XyAndChannels = 3,
    Tc = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ColorMode {
    #[default]
    None = 0,
    Brightness = 1,
    Cct = 2,
    Xy = 3,
    Rgb = 4,
    Rgbwaf = 5,
    Unknown = 6,
}

impl ColorMode {
    #[must_use]
    pub const fn states_a_colour(self) -> bool {
        !matches!(self, Self::None | Self::Unknown)
    }

    #[must_use]
    pub const fn speaks_of_a_colour(self) -> bool {
        !matches!(self, Self::None)
    }

    #[must_use]
    pub const fn needs_dt8(self) -> bool {
        matches!(self, Self::Cct | Self::Xy | Self::Rgb | Self::Rgbwaf)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum CommissioningStep {
    Initialise = 0,
    Randomise = 1,
    SearchAddress = 2,
    Compare = 3,
    ProgramShortAddress = 4,
    VerifyShortAddress = 5,
    QueryShortAddress = 6,
    Withdraw = 7,
    Terminate = 8,
}

#[cfg(test)]
mod commissioning_step_wire_tests {
    use super::CommissioningStep;

    const PHYSICAL_SELECTION_RESERVED: u8 = 9;

    fn pinned(step: CommissioningStep) -> u8 {
        match step {
            CommissioningStep::Initialise => 0,
            CommissioningStep::Randomise => 1,
            CommissioningStep::SearchAddress => 2,
            CommissioningStep::Compare => 3,
            CommissioningStep::ProgramShortAddress => 4,
            CommissioningStep::VerifyShortAddress => 5,
            CommissioningStep::QueryShortAddress => 6,
            CommissioningStep::Withdraw => 7,
            CommissioningStep::Terminate => 8,
        }
    }

    #[test]
    fn every_step_travels_as_its_pinned_value() {
        for value in 0..PHYSICAL_SELECTION_RESERVED {
            let step: CommissioningStep =
                postcard::from_bytes(&[value]).expect("every value below the reserve is a step");
            assert_eq!(pinned(step), value, "{step:?} moved");
            assert_eq!(step as u8, value, "{step:?} discriminant");
            assert_eq!(postcard::to_allocvec(&step).expect("encode"), vec![value]);
        }
    }

    #[test]
    fn the_physical_selection_value_stays_reserved() {
        assert!(
            postcard::from_bytes::<CommissioningStep>(&[PHYSICAL_SELECTION_RESERVED]).is_err(),
            "a variant took the value reserved for PHYSICAL SELECTION"
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum InitialiseScope {
    All = 0,
    Unaddressed = 1,
    Short = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum IdentifyMechanism {
    BlinkRecallMaxMin = 0,
    IdentifyDevice = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ObservedKind {
    TargetStateObserved = 0,
    SceneRecallObserved = 1,
    UnknownObserved = 2,
    LevelTransitionObserved = 3,
    SceneWriteObserved = 4,
    SceneRemovalObserved = 5,
    DimmingObserved = 6,
    FadeStopObserved = 7,
    GroupAddObserved = 8,
    GroupRemovalObserved = 9,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum LevelTransition {
    RecallMaxLevel = 0,
    RecallMinLevel = 1,
    StepUp = 2,
    StepDown = 3,
    StepDownAndOff = 4,
    OnAndStepUp = 5,
    GoToLastActiveLevel = 6,
    Up = 7,
    Down = 8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum LevelPreset {
    MaxLevel = 0,
    MinLevel = 1,
}

impl LevelPreset {
    #[must_use]
    pub const fn transition(self) -> LevelTransition {
        match self {
            Self::MaxLevel => LevelTransition::RecallMaxLevel,
            Self::MinLevel => LevelTransition::RecallMinLevel,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DimDirection {
    Up = 0,
    Down = 1,
}

impl DimDirection {
    #[must_use]
    pub const fn transition(self) -> LevelTransition {
        match self {
            Self::Up => LevelTransition::Up,
            Self::Down => LevelTransition::Down,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum StepKind {
    Up = 0,
    Down = 1,
    OnAndUp = 2,
    DownAndOff = 3,
}

impl StepKind {
    #[must_use]
    pub const fn transition(self) -> LevelTransition {
        match self {
            Self::Up => LevelTransition::StepUp,
            Self::Down => LevelTransition::StepDown,
            Self::OnAndUp => LevelTransition::OnAndStepUp,
            Self::DownAndOff => LevelTransition::StepDownAndOff,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DecodeStatus {
    Decoded = 0,
    Unsupported = 1,
    Ambiguous = 2,
    Invalid = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ObservedFrameWidth {
    Forward16 = 0,
    Forward24 = 1,
    Backward8 = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum InputEventKind {
    Generic = 0,
    Button = 1,
    Occupancy = 2,
    Position = 3,
    Illuminance = 4,
}

impl InputEventKind {
    #[must_use]
    pub const fn is_reading(self) -> bool {
        matches!(self, Self::Occupancy | Self::Position | Self::Illuminance)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoomVerb {
    Toggle = 0,
    On = 1,
    Off = 2,
    UsualOn = 3,
    DimAlternate = 4,
    GoodNight = 5,
    GoodMorning = 6,
    DimUp = 7,
    DimDown = 8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NightScope {
    House,
    RoomAndItsOwn(u8),
    Rooms(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NightMarks {
    pub house: bool,
    pub rooms: u32,
}

impl RoomVerb {
    pub const ALL: [Self; 9] = [
        Self::Toggle, Self::On, Self::Off, Self::UsualOn, Self::DimAlternate, Self::GoodNight, Self::GoodMorning, Self::DimUp,
        Self::DimDown,
    ];

    #[must_use]
    pub const fn is_of_the_night(self) -> bool {
        matches!(self, Self::GoodNight | Self::GoodMorning)
    }

    #[must_use]
    pub const fn dims(self) -> bool {
        matches!(self, Self::DimAlternate | Self::DimUp | Self::DimDown)
    }

    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|verb| verb.code() == code)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum InputDeviceLifecycleKind {
    PowerCycle = 0,
}

// IEC 62386-333 Table 2
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ManualConfigSource {
    Instance103 { instance_type: u8, variable_bit: u8 },
    Instance3xx { instance_type: u8, variable_bit: u8 },
    Device { variable_bit: u8 },
    ShortAddress { previous: Option<u8> },
    InstanceFeature { feature_type: u8, variable_bit: u8 },
    DeviceFeature { feature_type: u8, variable_bit: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ButtonPortMode {
    FourKeys,
    EncoderAndTwoKeys,
    EncoderWithPushAndKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ButtonLink {
    Present,
    NotAnswering,
    Paused,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ButtonPause {
    Standby,
    QuiescentMode,
    AdapterDisabled,
    BusJob,
}

// IEC 62386-103 Table 15
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ButtonAnswer {
    Silence,
    Garbled,
    Status(u8),
}

// DiiA 351 §7
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProbeAudience {
    Segment,
    GroupThenSegment(u8),
    Group(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum HclAlgorithm {
    Stepped = 0,
    Interpolated = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum HclTimeRef {
    Absolute = 0,
    Sunrise = 1,
    Sunset = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum HclLevelMode {
    Absolute = 0,
    LastActive = 1,
    None = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum HclTargetScope {
    Group = 0,
    Broadcast = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HclOverrideTarget {
    Group { group_id: u8 },
    Broadcast,
    VirtualLamp { virtual_lamp_id: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Dali103InstanceAction {
    CancelHoldTimer = 0,
    CatchMovement = 1,
}

#[cfg(test)]
mod status_name_tests {
    use super::OperationStatus;

    #[test]
    fn every_status_round_trips_through_its_rest_name() {
        for status in [
            OperationStatus::Accepted,
            OperationStatus::Running,
            OperationStatus::Succeeded,
            OperationStatus::Failed,
            OperationStatus::TimedOut,
            OperationStatus::Cancelled,
        ] {
            assert_eq!(
                OperationStatus::from_rest_name(status.rest_name()),
                Some(status),
                "{} did not round-trip",
                status.rest_name()
            );
        }
        assert_eq!(OperationStatus::from_rest_name("running "), None);
        assert_eq!(OperationStatus::from_rest_name(""), None);
    }

    #[test]
    fn only_the_four_ended_states_are_terminal() {
        assert!(!OperationStatus::Accepted.is_terminal());
        assert!(!OperationStatus::Running.is_terminal());
        for status in [
            OperationStatus::Succeeded,
            OperationStatus::Failed,
            OperationStatus::TimedOut,
            OperationStatus::Cancelled,
        ] {
            assert!(status.is_terminal(), "{}", status.rest_name());
        }
    }
}
