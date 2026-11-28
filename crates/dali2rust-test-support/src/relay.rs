use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, PoisonError};

use dali2rust_platform::cluster_link::NeighbourAddress;
use dali2rust_platform::http_fetch::{FetchError, FetchRequest, FetchResponse, HttpFetch};

const NODES: usize = 8;

#[derive(Debug, Default)]
pub struct NeighbourTable {
    bases: Mutex<[Option<String>; NODES]>,
}

impl NeighbourTable {
    pub fn set(&self, node: u8, base: &str) {
        let mut bases = self.bases.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = bases.get_mut(usize::from(node)) {
            *slot = Some(base.to_owned());
        }
    }
}

impl NeighbourAddress for NeighbourTable {
    fn base_url(&self, node: u8, _source: [u8; 4]) -> Option<String> {
        self.bases.lock().unwrap_or_else(PoisonError::into_inner).get(usize::from(node))?.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenRequest {
    pub base: String,
    pub method: String,
    pub path: String,
    pub body: String,
}

pub type ScriptedAnswer = Result<FetchResponse, FetchError>;

#[derive(Debug, Default)]
struct Script {
    answers: VecDeque<ScriptedAnswer>,
    seen: Vec<SeenRequest>,
    held: bool,
}

#[derive(Debug, Default)]
pub struct ScriptedFetch {
    script: Mutex<Script>,
    released: Condvar,
}

impl ScriptedFetch {
    pub fn answer(&self, answer: ScriptedAnswer) {
        self.lock().answers.push_back(answer);
    }

    pub fn answer_with(&self, status: u16, body: &str) {
        self.answer(Ok(FetchResponse { status, body: body.as_bytes().to_vec() }));
    }

    pub fn hold(&self) {
        self.lock().held = true;
    }

    pub fn release(&self) {
        self.lock().held = false;
        self.released.notify_all();
    }

    pub fn seen(&self) -> Vec<SeenRequest> {
        self.lock().seen.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Script> {
        self.script.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HttpFetch for ScriptedFetch {
    fn exchange(&self, base: &str, request: &FetchRequest<'_>) -> ScriptedAnswer {
        let mut script = self.lock();
        script.seen.push(SeenRequest {
            base: base.to_owned(),
            method: request.method.to_owned(),
            path: request.path.to_owned(),
            body: String::from_utf8_lossy(request.body).into_owned(),
        });
        while script.held {
            script = self.released.wait(script).unwrap_or_else(PoisonError::into_inner);
        }
        script.answers.pop_front().unwrap_or(Err(FetchError::Deadline))
    }
}
