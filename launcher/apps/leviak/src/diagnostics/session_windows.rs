//! Runs are not recorded here: what watches the title from outside and what reads its crash is
//! made of Linux's own calls. Reports a person writes are sent as elsewhere.

use std::time::Instant;

use leviak_core::diagnostics::StartupStep;
use serde::{Deserialize, Serialize};

use super::gpu;
use crate::run::{self, Session, TitleHandoff, channel::Message, child::Exit, driver::Gpu, failure::Failure, plan::Plan, spec::Spec};

/// What the title is given to be recorded by: nothing.
#[derive(Serialize, Deserialize)]
pub struct Handoff {}

impl Handoff {
    pub fn install(self) {}
}

/// Never made.
pub enum Recorder {}

impl Recorder {
    pub fn refused(_: &Failure, _: StartupStep) {}

    pub fn start(_: &Session) -> Option<Self> {
        None
    }

    pub fn shaders_done(&mut self, _: Instant) {
        match *self {}
    }

    pub fn arm(&mut self, _: &mut Spec<TitleHandoff>, _: &Plan) {
        match *self {}
    }

    pub fn spawned(&self, _: i32) {
        match *self {}
    }

    pub fn heard(&self, _: &Message, _: &[Gpu]) {
        match *self {}
    }

    pub fn interrupted(&self, _: Exit) -> Option<bool> {
        match *self {}
    }

    pub fn ended(&mut self, _: Option<Exit>) {
        match *self {}
    }

    pub fn finish(self, _: Exit, _: run::Outcome, _: &gpu::Evidence<'_>) {
        match self {}
    }
}
