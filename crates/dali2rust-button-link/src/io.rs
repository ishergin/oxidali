#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Io {
    Busy,
    Done,
    Failed,
}
