//! Which network path carries the traffic: the local network first, then a direct internet path,
//! then Tailscale, then the relay. Within one kind the RTT decides, with enough hysteresis that
//! jitter does not flip the path back and forth (a flip shows up as an audio glitch).

use std::time::Duration;

use iroh::endpoint::transports::{Addr, PathSelection, PathSelectionContext, PathSelectionData, PathSelector};

use super::{ip_kind, PathKind};

/// A path of the same kind replaces the current one only if its RTT is lower by at least this.
const RTT_SWITCH: Duration = Duration::from_millis(5);

#[derive(Debug)]
pub(super) struct PreferLan;

impl PathSelector for PreferLan {
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
        let mut current: Option<Candidate> = None;
        let mut best: Option<(PathSelectionData<'_>, Candidate)> = None;
        for path in ctx.paths() {
            let Some(stats) = path.stats() else { continue };
            let addr = path.network_path();
            let c = Candidate { rank: rank(kind(&addr.remote())), rtt: stats.rtt };
            // The same path can be listed once per connection: its best RTT counts.
            if ctx.current() == Some(addr) && current.is_none_or(|cur| c.rtt < cur.rtt) {
                current = Some(c);
            }
            if best.as_ref().is_none_or(|(_, b)| (c.rank, c.rtt) < (b.rank, b.rtt)) {
                best = Some((path, c));
            }
        }
        let mut selection = PathSelection::none();
        if let Some((path, c)) = best {
            if current.is_none_or(|cur| replaces(c, cur)) {
                selection.set(&path);
            }
        }
        selection
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    rank: u8,
    rtt: Duration,
}

fn replaces(new: Candidate, current: Candidate) -> bool {
    new.rank < current.rank || (new.rank == current.rank && new.rtt + RTT_SWITCH <= current.rtt)
}

fn kind(addr: &Addr) -> PathKind {
    match addr {
        Addr::Ip(sa) => ip_kind(sa.ip()),
        Addr::Relay(..) => PathKind::Relay,
        _ => PathKind::Direct,
    }
}

fn rank(kind: PathKind) -> u8 {
    match kind {
        PathKind::Lan => 0,
        PathKind::Direct => 1,
        PathKind::Tailscale => 2,
        PathKind::Relay => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: PathKind, rtt_ms: u64) -> Candidate {
        Candidate { rank: rank(kind), rtt: Duration::from_millis(rtt_ms) }
    }

    #[test]
    fn lan_wins_over_a_faster_tailscale_path() {
        assert!(replaces(at(PathKind::Lan, 40), at(PathKind::Tailscale, 5)));
        assert!(!replaces(at(PathKind::Tailscale, 5), at(PathKind::Lan, 40)));
    }

    #[test]
    fn relay_is_the_last_resort() {
        for kind in [PathKind::Lan, PathKind::Direct, PathKind::Tailscale] {
            assert!(replaces(at(kind, 300), at(PathKind::Relay, 10)));
            assert!(!replaces(at(PathKind::Relay, 10), at(kind, 300)));
        }
    }

    #[test]
    fn jitter_does_not_flip_paths_of_one_kind() {
        assert!(!replaces(at(PathKind::Lan, 6), at(PathKind::Lan, 10)));
        assert!(replaces(at(PathKind::Lan, 5), at(PathKind::Lan, 10)));
    }
}
