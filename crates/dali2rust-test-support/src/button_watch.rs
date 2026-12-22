use std::borrow::Cow;
use std::sync::Mutex;

use dali2rust_contracts::msg::OperationType;
use dali2rust_domain::registry::{ButtonWatchReadPort, ButtonWatchView, OperationReadPort, OperationView};

#[derive(Default)]
pub struct WatchedButtons(Mutex<ButtonWatchView>);

impl WatchedButtons {
    #[must_use]
    pub fn at(short_addresses: &[u8], controllers_group: Option<u8>) -> Self {
        let buttons = Self::default();
        buttons.change(|view| {
            view.adapter_enabled = true;
            view.watched = true;
            view.short_addresses = short_addresses.iter().fold(0, |mask, short| mask | 1 << short);
            view.controllers_group = controllers_group;
        });
        buttons
    }

    pub fn change(&self, change: impl FnOnce(&mut ButtonWatchView)) {
        change(&mut self.0.lock().expect("watched buttons"));
    }
}

impl ButtonWatchReadPort for WatchedButtons {
    fn button_watch(&self, adapter_id: u8) -> ButtonWatchView {
        if adapter_id == 0 { *self.0.lock().expect("watched buttons") } else { ButtonWatchView::default() }
    }
}

#[derive(Default)]
pub struct RunningOperation(Mutex<Option<OperationType>>);

impl RunningOperation {
    pub fn set(&self, running: Option<OperationType>) {
        *self.0.lock().expect("running operation") = running;
    }
}

impl OperationReadPort for RunningOperation {
    fn operation_status(&self, _operation_id: &str) -> Option<Cow<'static, str>> {
        None
    }

    fn operation_view(&self, _operation_id: &str) -> Option<OperationView> {
        None
    }

    fn list_operation_keys(&self) -> Vec<String> {
        Vec::new()
    }

    fn has_active_operation(&self, operation_type: OperationType, adapter_id: u8) -> bool {
        adapter_id == 0 && *self.0.lock().expect("running operation") == Some(operation_type)
    }
}
