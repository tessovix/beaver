//! The A/B test of the effort advice: the arm of a session, and the line for the user.
//! This module has no I/O.

use serde::{Deserialize, Serialize};

use super::effort::Advice;

/// The arm of a session in the A/B test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arm {
    /// The session can see the advice line.
    Show,
    /// The session never sees the advice line.
    Control,
}

impl Arm {
    /// The name of the arm, as in the record.
    pub fn name(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Control => "control",
        }
    }
}

/// The arm of a session from its salted hash. An even last hex digit is `Show`, an odd digit is
/// `Control`. A hash that does not end in a hex digit is `Control`: no line shows. The arm is
/// stable for the session.
pub fn arm_of(session_hash: &str) -> Arm {
    match session_hash.chars().last().and_then(|c| c.to_digit(16)) {
        Some(digit) if digit % 2 == 0 => Arm::Show,
        _ => Arm::Control,
    }
}

/// The line for the user. A tested advice shows the cost ratio. An untested advice asks for a test.
pub fn advice_line(advice: &Advice) -> String {
    let to = advice.to.name();
    match advice.cost_ratio {
        Some(ratio) => format!(
            "Beaver: tasks here cost about {ratio:.1}x more at {} than at {to}. Try /effort {to}.",
            advice.from.name()
        ),
        None => {
            format!("Beaver: no numbers for {to} effort here yet. Try /effort {to} to measure it.")
        }
    }
}

/// The text that `beaver saver effort ab` prints once.
pub const PLAN_TEXT: &str = "The effort saver is ab.\n\
A/B test of the effort advice, on your normal sessions:\n\
- Show: half of the sessions see one advice line, once for each session.\n\
- Control: the other half see nothing.\n\
- Beaver picks the arm from the hash of the session id. The arm does not change.\n\
- Beaver measures the cost of passed tasks of both arms in the breakdown.\n\
- Stop rule: each arm has 30 passed tasks, or 14 days have passed. Then the result shows.\n\
- No extra runs: Beaver starts no session and spends no tokens on its own.\n\
To stop, run: beaver saver effort off";
