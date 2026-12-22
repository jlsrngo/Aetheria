#[derive(Debug, Clone, Default)]
pub struct DialogFocusTrapState {
    pub active: bool,
    pub return_focus_id: Option<String>,
}

impl DialogFocusTrapState {
    pub fn activate(&mut self, return_id: Option<String>) {
        self.active = true;
        self.return_focus_id = return_id;
    }

    pub fn release(&mut self) -> Option<String> {
        self.active = false;
        self.return_focus_id.take()
    }
}
