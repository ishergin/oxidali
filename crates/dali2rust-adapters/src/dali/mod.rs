pub mod phy;
pub mod transport;

#[cfg(not(target_os = "espidf"))]
pub use transport::mock::MockDaliTransport;

#[cfg(target_os = "espidf")]
pub use transport::esp_idf::{EspIdfDaliError, EspIdfDaliTransport};
