//! Reads the turntable's answers.

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Reply {
    /// The command was accepted, and any movement has started.
    Accepted,
    Data(String),
    /// The error number.
    Refused(String),
    /// A turn ended at this angle. Only its value modulo 360 has a meaning.
    TurnEnded(f64),
    /// The table is level.
    Levelled,
    Unknown(String),
}

impl Reply {
    fn parse(message: &str) -> Self {
        let text = message.trim().trim_end_matches(';');
        if text == "+OK" {
            Self::Accepted
        } else if text == "+OK,TOZERO" {
            Self::Levelled
        } else if let Some(data) = text.strip_prefix("+DATA=") {
            Self::Data(data.to_owned())
        } else if let Some(number) = text.strip_prefix("+FAIL,ERR=") {
            Self::Refused(number.to_owned())
        } else if let Some(angle) = text.strip_prefix(TURN_ENDED).and_then(number) {
            Self::TurnEnded(angle)
        } else {
            Self::Unknown(text.to_owned())
        }
    }
}

const TURN_ENDED: &str = "+OK,TURNANGLE=";

/// Refuses "NaN" and "inf", which Rust would accept.
pub(crate) fn number(text: &str) -> Option<f64> {
    text.parse().ok().filter(|n: &f64| n.is_finite())
}

/// Puts messages together from the pieces that Bluetooth delivers.
///
/// Every message starts with `+` and ends with `;`, except for the end of a
/// turn, which has no `;`.
#[derive(Debug, Default)]
pub(crate) struct Replies {
    unfinished: String,
}

impl Replies {
    pub fn add(&mut self, piece: &[u8]) -> Vec<Reply> {
        self.unfinished.push_str(&String::from_utf8_lossy(piece));
        let mut replies = Vec::new();
        while let Some(end) = self.end_of_first() {
            let rest = self.unfinished.split_off(end);
            let message = std::mem::replace(&mut self.unfinished, rest);
            if message.contains('+') {
                replies.push(Reply::parse(&message));
            }
        }
        replies
    }

    /// Call it when nothing more came for a while: a turn that ended with an
    /// unusual number of decimals is complete then.
    pub fn after_silence(&mut self) -> Option<Reply> {
        let reply = Reply::parse(&self.unfinished);
        let is_complete = matches!(reply, Reply::TurnEnded(_));
        is_complete.then(|| {
            self.unfinished.clear();
            reply
        })
    }

    fn end_of_first(&self) -> Option<usize> {
        let text = &self.unfinished;
        let next_start = text.char_indices().skip(1).find(|(_, c)| *c == '+');
        let next_start = next_start.map(|(index, _)| index);
        let semicolon = text.find(';').map(|index| index + 1);
        match (semicolon, next_start) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (None, None) => is_whole_turn_end(text).then_some(text.len()),
            (end, None) | (None, end) => end,
        }
    }
}

/// With two decimals it can't go on. With fewer, the rest may still come.
fn is_whole_turn_end(text: &str) -> bool {
    let angle = text.trim().strip_prefix(TURN_ENDED);
    let decimals = angle.and_then(|a| a.split_once('.')).map(|(_, d)| d);
    decimals.is_some_and(|d| d.len() == 2 && d.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of each message, as the turntable sends them.
    const STREAM: &str = "+OK;+OK,TURNANGLE=-330.01+DATA=HW.V0.02,SW.V3.28;+FAIL,ERR=004;\
                          +OK,TOZERO;+DATA=-26.8;+WHAT;+OK,TURNANGLE=89.99";

    fn expected() -> Vec<Reply> {
        vec![
            Reply::Accepted,
            Reply::TurnEnded(-330.01),
            Reply::Data("HW.V0.02,SW.V3.28".to_owned()),
            Reply::Refused("004".to_owned()),
            Reply::Levelled,
            Reply::Data("-26.8".to_owned()),
            Reply::Unknown("+WHAT".to_owned()),
            Reply::TurnEnded(89.99),
        ]
    }

    #[test]
    fn messages_survive_being_cut_anywhere() {
        for first in 0..=STREAM.len() {
            for second in first..=STREAM.len() {
                let mut replies = Replies::default();
                let mut found = replies.add(&STREAM.as_bytes()[..first]);
                found.extend(replies.add(&STREAM.as_bytes()[first..second]));
                found.extend(replies.add(&STREAM.as_bytes()[second..]));
                assert_eq!(found, expected(), "cut at {first} and {second}");
            }
        }
    }

    #[test]
    fn silence_completes_only_the_end_of_a_turn() {
        let mut replies = Replies::default();
        assert_eq!(replies.after_silence(), None);
        assert!(replies.add(b"+OK,TURNANGLE=0.0").is_empty());
        assert_eq!(replies.after_silence(), Some(Reply::TurnEnded(0.0)));
        assert_eq!(replies.after_silence(), None);
        assert!(replies.add(b"+DATA=1").is_empty());
        assert_eq!(replies.after_silence(), None);
        assert_eq!(replies.add(b"2;"), [Reply::Data("12".to_owned())]);
    }

    #[test]
    fn damaged_messages_do_not_hide_the_next_one() {
        let mut replies = Replies::default();
        assert_eq!(
            replies.add(b"\xff\xfe;\r\n+OK;+OK,TURNANGLE=nan;+OK;"),
            [
                Reply::Accepted,
                Reply::Unknown("+OK,TURNANGLE=nan".to_owned()),
                Reply::Accepted
            ]
        );
    }
}
