pub mod address;
pub mod bus_unit;
pub mod command;
pub mod event;
pub mod frame;
pub mod press_duty;

pub use address::{
    Device103Address, InitialiseScope103, InstanceAddress, ShortAddressOperand,
    MAX_DEVICE_GROUP, MAX_INSTANCE_GROUP, MAX_INSTANCE_INDEX, MAX_INSTANCE_TYPE, MAX_SHORT_ADDRESS,
    SHORT_ADDRESS_MASK,
};
pub use event::{
    button_filter, decode_event, instance_type, magnitude_filter, occupancy_filter, type_event,
    ButtonEvent, EventScheme, EventSource, InputEvent, MagnitudeEvent, OccupancyEvent,
    TypedInputEvent, EVENT_INFO_MASK,
};
pub use command::{
    feedback_capability, feedback_colour_capability, AbsoluteInput302Command, Button301Command,
    Command103Metadata, Device103Command, Feedback332Command, FeedbackOpcodeMap,
    Instance103Command, LightSensor304Command, Manual333Command, Occupancy303Command,
    Special103Command,
    FEEDBACK_COLOUR_MAX, FEEDBACK_COLOUR_MIN, MANUAL_CONFIG_BYTE_MAX, MANUAL_CONFIG_DEVICE_MAX,
    MANUAL_CONFIG_DEVICE_SHORT_ADDRESS, MANUAL_CONFIG_INSTANCE_103_MAX,
};
pub use frame::ForwardFrame24;

pub const INSTANCE_STATUS_ACTIVE: u8 = 1 << 1;
