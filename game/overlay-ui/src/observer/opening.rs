//! What a player's opening says about their chances beyond everything else the advantage reads:
//! the structures they started before their matchup's reading begins, read through a tree of
//! questions about them fitted on ShieldBattery's games ([`OpeningTree`]). A tree's leaves are what
//! an opening is worth in log odds of winning beyond the two players' rating, as good players play
//! it: the games were weighted by their players' level, twice as much for every 200 rating.

use crate::observer::RaceView;
use crate::playback_controls::{FASTEST_SPEED_INDEX, FRAME_DELAY_MS};

/// One structure a player started, as an opening is read: on the first sample that showed it as
/// its kind.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Started {
    /// The frame of the first sample that showed it as `unit_id`.
    pub frame: u32,
    /// Its id in units.dat: what it is, or for a zerg building turning into another, what it is
    /// turning into.
    pub unit_id: u16,
    /// The tile it stands on: its center's pixel over 32.
    pub tile: (i32, i32),
}

/// One node of an [`OpeningTree`].
pub enum Node {
    /// Go on to the node numbered `left` if input `input` is at or below `threshold`, and to
    /// `right` otherwise.
    Question {
        input: u16,
        threshold: f32,
        left: u16,
        right: u16,
    },
    /// What an opening that reaches it is worth.
    Leaf(f32),
}

/// A tree that values one race's openings in one matchup. Its inputs, numbered in this order, are
/// for each of its kinds of structure how many were started, whether the first stands nearer the
/// opponent's start than its own (1 or 0), and when the first and the second were started, in
/// seconds of game time ([`NEVER`] for one not started); then for each of its pairs whether the
/// first kind's first was started before the second's (1 or 0).
pub struct OpeningTree {
    pub kinds: &'static [u16],
    pub pairs: &'static [(u16, u16)],
    /// The root first.
    pub nodes: &'static [Node],
}

/// When a structure never started is taken to start, in seconds: later than any opening.
const NEVER: f32 = 9999.0;

/// Seconds of game time `frame` is into a game, at the fastest speed, rounded to the nearest.
fn seconds(frame: u32) -> f32 {
    let delay = u64::from(FRAME_DELAY_MS[FASTEST_SPEED_INDEX as usize]);
    ((u64::from(frame) * delay + 500) / 1000) as f32
}

fn distance_squared(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    dx * dx + dy * dy
}

impl OpeningTree {
    /// What the opening of a player who started `started` (in the order seen) is worth: the
    /// structures seen by frame `cut`, their start at tile `own` and their opponent's at `theirs`.
    pub fn value(&self, started: &[Started], own: (i32, i32), theirs: (i32, i32), cut: u32) -> f32 {
        let inputs = self.inputs(started, own, theirs, cut);
        let mut at = 0;
        loop {
            match self.nodes[at] {
                Node::Leaf(value) => return value,
                Node::Question {
                    input,
                    threshold,
                    left,
                    right,
                } => {
                    at = match inputs[input as usize] <= threshold {
                        true => left,
                        false => right,
                    } as usize;
                }
            }
        }
    }

    fn inputs(
        &self,
        started: &[Started],
        own: (i32, i32),
        theirs: (i32, i32),
        cut: u32,
    ) -> Vec<f32> {
        let of_kind = |kind: u16| {
            started
                .iter()
                .filter(move |structure| structure.frame <= cut && structure.unit_id == kind)
        };
        let first_at = |kind: u16| {
            of_kind(kind)
                .next()
                .map_or(NEVER, |first| seconds(first.frame))
        };
        let mut inputs = Vec::with_capacity(4 * self.kinds.len() + self.pairs.len());
        for &kind in self.kinds {
            let mut each = of_kind(kind);
            let (first, second) = (each.next(), each.next());
            let proxy = first.is_some_and(|first| {
                distance_squared(first.tile, theirs) < distance_squared(first.tile, own)
            });
            inputs.extend([
                of_kind(kind).count() as f32,
                f32::from(u8::from(proxy)),
                first.map_or(NEVER, |first| seconds(first.frame)),
                second.map_or(NEVER, |second| seconds(second.frame)),
            ]);
        }
        for &(earlier, later) in self.pairs {
            inputs.push(f32::from(u8::from(first_at(earlier) < first_at(later))));
        }
        inputs
    }
}

/// The tree for a player of `race` facing one of `opponent`, `None` while either is still a random
/// pick.
pub fn tree(race: RaceView, opponent: RaceView) -> Option<&'static OpeningTree> {
    use RaceView::*;
    Some(match (race, opponent) {
        (Random, _) | (_, Random) => return None,
        (Zerg, Terran) => &ZERG_AGAINST_TERRAN,
        (Terran, Zerg) => &TERRAN_AGAINST_ZERG,
        (Zerg, Protoss) => &ZERG_AGAINST_PROTOSS,
        (Protoss, Zerg) => &PROTOSS_AGAINST_ZERG,
        (Protoss, Terran) => &PROTOSS_AGAINST_TERRAN,
        (Terran, Protoss) => &TERRAN_AGAINST_PROTOSS,
        (Terran, Terran) => &TERRAN_AGAINST_TERRAN,
        (Protoss, Protoss) => &PROTOSS_AGAINST_PROTOSS,
        (Zerg, Zerg) => &ZERG_AGAINST_ZERG,
    })
}

const ZERG_AGAINST_TERRAN: OpeningTree = OpeningTree {
    kinds: &[142, 149, 131, 132, 146, 141, 135],
    pairs: &[
        (142, 149),
        (142, 131),
        (142, 132),
        (142, 146),
        (142, 141),
        (149, 131),
        (149, 132),
        (149, 146),
        (149, 141),
        (131, 132),
        (131, 146),
        (131, 141),
        (132, 146),
        (132, 141),
        (146, 141),
    ],
    nodes: &[
        Node::Question {
            input: 26,
            threshold: 237.0,
            left: 1,
            right: 4,
        },
        Node::Question {
            input: 14,
            threshold: 187.0,
            left: 2,
            right: 3,
        },
        Node::Leaf(0.455205),
        Node::Leaf(0.0993028),
        Node::Question {
            input: 2,
            threshold: 113.0,
            left: 5,
            right: 20,
        },
        Node::Question {
            input: 2,
            threshold: 61.0,
            left: 6,
            right: 7,
        },
        Node::Leaf(-0.17786),
        Node::Question {
            input: 2,
            threshold: 67.0,
            left: 8,
            right: 15,
        },
        Node::Question {
            input: 10,
            threshold: 142.0,
            left: 9,
            right: 14,
        },
        Node::Question {
            input: 2,
            threshold: 64.0,
            left: 10,
            right: 11,
        },
        Node::Leaf(0.531936),
        Node::Question {
            input: 14,
            threshold: 209.0,
            left: 12,
            right: 13,
        },
        Node::Leaf(0.0753316),
        Node::Leaf(0.470535),
        Node::Leaf(0.160894),
        Node::Question {
            input: 10,
            threshold: 127.0,
            left: 16,
            right: 19,
        },
        Node::Question {
            input: 14,
            threshold: 169.0,
            left: 17,
            right: 18,
        },
        Node::Leaf(0.428041),
        Node::Leaf(0.0877794),
        Node::Leaf(-0.0560702),
        Node::Question {
            input: 10,
            threshold: 105.0,
            left: 21,
            right: 32,
        },
        Node::Question {
            input: 6,
            threshold: 121.0,
            left: 22,
            right: 23,
        },
        Node::Leaf(0.0610521),
        Node::Question {
            input: 11,
            threshold: 234.0,
            left: 24,
            right: 25,
        },
        Node::Leaf(0.0422824),
        Node::Question {
            input: 14,
            threshold: 188.0,
            left: 26,
            right: 27,
        },
        Node::Leaf(-0.130774),
        Node::Question {
            input: 2,
            threshold: 120.0,
            left: 28,
            right: 31,
        },
        Node::Question {
            input: 18,
            threshold: 238.0,
            left: 29,
            right: 30,
        },
        Node::Leaf(-0.323878),
        Node::Leaf(0.000833264),
        Node::Leaf(0.10542),
        Node::Leaf(-0.222336),
    ],
};

const TERRAN_AGAINST_ZERG: OpeningTree = OpeningTree {
    kinds: &[111, 110, 106, 112, 113, 122, 125, 114, 120, 123],
    pairs: &[
        (111, 110),
        (111, 106),
        (111, 112),
        (111, 113),
        (111, 122),
        (110, 106),
        (110, 112),
        (110, 113),
        (110, 122),
        (106, 112),
        (106, 113),
        (106, 122),
        (112, 113),
        (112, 122),
        (113, 122),
    ],
    nodes: &[
        Node::Question {
            input: 14,
            threshold: 221.0,
            left: 1,
            right: 14,
        },
        Node::Question {
            input: 2,
            threshold: 89.0,
            left: 2,
            right: 11,
        },
        Node::Question {
            input: 22,
            threshold: 207.0,
            left: 3,
            right: 8,
        },
        Node::Question {
            input: 22,
            threshold: 190.0,
            left: 4,
            right: 5,
        },
        Node::Leaf(0.198991),
        Node::Question {
            input: 14,
            threshold: 215.0,
            left: 6,
            right: 7,
        },
        Node::Leaf(0.50987),
        Node::Leaf(0.256967),
        Node::Question {
            input: 10,
            threshold: 161.0,
            left: 9,
            right: 10,
        },
        Node::Leaf(0.319941),
        Node::Leaf(0.0455804),
        Node::Question {
            input: 22,
            threshold: 195.0,
            left: 12,
            right: 13,
        },
        Node::Leaf(0.190483),
        Node::Leaf(-0.20506),
        Node::Question {
            input: 2,
            threshold: 87.0,
            left: 15,
            right: 36,
        },
        Node::Question {
            input: 18,
            threshold: 144.0,
            left: 16,
            right: 17,
        },
        Node::Leaf(0.223798),
        Node::Question {
            input: 26,
            threshold: 151.0,
            left: 18,
            right: 19,
        },
        Node::Leaf(-0.198731),
        Node::Question {
            input: 25,
            threshold: 0.0,
            left: 20,
            right: 29,
        },
        Node::Question {
            input: 10,
            threshold: 212.0,
            left: 21,
            right: 24,
        },
        Node::Question {
            input: 36,
            threshold: 0.0,
            left: 22,
            right: 23,
        },
        Node::Leaf(0.00189862),
        Node::Leaf(0.306806),
        Node::Question {
            input: 2,
            threshold: 78.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(-0.44581),
        Node::Question {
            input: 10,
            threshold: 239.0,
            left: 27,
            right: 28,
        },
        Node::Leaf(-0.365304),
        Node::Leaf(0.0071857),
        Node::Question {
            input: 30,
            threshold: 229.0,
            left: 30,
            right: 31,
        },
        Node::Leaf(0.384303),
        Node::Question {
            input: 2,
            threshold: 57.0,
            left: 32,
            right: 33,
        },
        Node::Leaf(0.286151),
        Node::Question {
            input: 10,
            threshold: 180.0,
            left: 34,
            right: 35,
        },
        Node::Leaf(0.256223),
        Node::Leaf(-0.119878),
        Node::Question {
            input: 6,
            threshold: 239.0,
            left: 37,
            right: 44,
        },
        Node::Question {
            input: 10,
            threshold: 221.0,
            left: 38,
            right: 43,
        },
        Node::Question {
            input: 18,
            threshold: 229.0,
            left: 39,
            right: 40,
        },
        Node::Leaf(0.0744779),
        Node::Question {
            input: 14,
            threshold: 239.0,
            left: 41,
            right: 42,
        },
        Node::Leaf(-0.0237335),
        Node::Leaf(-0.21567),
        Node::Leaf(-0.328196),
        Node::Question {
            input: 3,
            threshold: 228.0,
            left: 45,
            right: 46,
        },
        Node::Leaf(-0.362085),
        Node::Leaf(-0.746786),
    ],
};

const ZERG_AGAINST_PROTOSS: OpeningTree = OpeningTree {
    kinds: &[142, 131, 149, 132, 135, 146],
    pairs: &[
        (142, 131),
        (142, 149),
        (142, 132),
        (142, 135),
        (142, 146),
        (131, 149),
        (131, 132),
        (131, 135),
        (131, 146),
        (149, 132),
        (149, 135),
        (149, 146),
        (132, 135),
        (132, 146),
        (135, 146),
    ],
    nodes: &[
        Node::Question {
            input: 6,
            threshold: 143.0,
            left: 1,
            right: 32,
        },
        Node::Question {
            input: 2,
            threshold: 76.0,
            left: 2,
            right: 13,
        },
        Node::Question {
            input: 7,
            threshold: 222.0,
            left: 3,
            right: 10,
        },
        Node::Question {
            input: 14,
            threshold: 225.0,
            left: 4,
            right: 5,
        },
        Node::Leaf(0.0120636),
        Node::Question {
            input: 7,
            threshold: 188.0,
            left: 6,
            right: 9,
        },
        Node::Question {
            input: 16,
            threshold: 0.0,
            left: 7,
            right: 8,
        },
        Node::Leaf(0.293606),
        Node::Leaf(0.0305146),
        Node::Leaf(0.00300989),
        Node::Question {
            input: 6,
            threshold: 134.0,
            left: 11,
            right: 12,
        },
        Node::Leaf(0.475848),
        Node::Leaf(0.0390889),
        Node::Question {
            input: 6,
            threshold: 102.0,
            left: 14,
            right: 17,
        },
        Node::Question {
            input: 6,
            threshold: 96.0,
            left: 15,
            right: 16,
        },
        Node::Leaf(-0.019676),
        Node::Leaf(0.151516),
        Node::Question {
            input: 2,
            threshold: 101.0,
            left: 18,
            right: 29,
        },
        Node::Question {
            input: 6,
            threshold: 125.0,
            left: 19,
            right: 24,
        },
        Node::Question {
            input: 14,
            threshold: 224.0,
            left: 20,
            right: 21,
        },
        Node::Leaf(-0.107168),
        Node::Question {
            input: 10,
            threshold: 161.0,
            left: 22,
            right: 23,
        },
        Node::Leaf(0.219205),
        Node::Leaf(-0.0230107),
        Node::Question {
            input: 10,
            threshold: 134.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(0.041298),
        Node::Question {
            input: 7,
            threshold: 188.0,
            left: 27,
            right: 28,
        },
        Node::Leaf(-0.0894545),
        Node::Leaf(-0.309193),
        Node::Question {
            input: 6,
            threshold: 110.0,
            left: 30,
            right: 31,
        },
        Node::Leaf(-0.188535),
        Node::Leaf(-0.470013),
        Node::Question {
            input: 10,
            threshold: 111.0,
            left: 33,
            right: 36,
        },
        Node::Question {
            input: 2,
            threshold: 64.0,
            left: 34,
            right: 35,
        },
        Node::Leaf(0.170066),
        Node::Leaf(-0.139023),
        Node::Question {
            input: 7,
            threshold: 239.0,
            left: 37,
            right: 38,
        },
        Node::Leaf(-0.3237),
        Node::Leaf(-0.759426),
    ],
};

const PROTOSS_AGAINST_ZERG: OpeningTree = OpeningTree {
    kinds: &[160, 166, 154, 157, 162, 164, 167, 172, 163],
    pairs: &[
        (160, 166),
        (160, 154),
        (160, 157),
        (160, 162),
        (160, 164),
        (166, 154),
        (166, 157),
        (166, 162),
        (166, 164),
        (154, 157),
        (154, 162),
        (154, 164),
        (157, 162),
        (157, 164),
        (162, 164),
    ],
    nodes: &[
        Node::Question {
            input: 10,
            threshold: 139.0,
            left: 1,
            right: 26,
        },
        Node::Question {
            input: 22,
            threshold: 240.0,
            left: 2,
            right: 19,
        },
        Node::Question {
            input: 10,
            threshold: 111.0,
            left: 3,
            right: 6,
        },
        Node::Question {
            input: 15,
            threshold: 240.0,
            left: 4,
            right: 5,
        },
        Node::Leaf(0.609481),
        Node::Leaf(0.320701),
        Node::Question {
            input: 6,
            threshold: 90.0,
            left: 7,
            right: 10,
        },
        Node::Question {
            input: 10,
            threshold: 132.0,
            left: 8,
            right: 9,
        },
        Node::Leaf(0.13057),
        Node::Leaf(-0.187614),
        Node::Question {
            input: 22,
            threshold: 202.0,
            left: 11,
            right: 12,
        },
        Node::Leaf(-0.038866),
        Node::Question {
            input: 6,
            threshold: 107.0,
            left: 13,
            right: 18,
        },
        Node::Question {
            input: 10,
            threshold: 126.0,
            left: 14,
            right: 15,
        },
        Node::Leaf(0.516056),
        Node::Question {
            input: 22,
            threshold: 209.0,
            left: 16,
            right: 17,
        },
        Node::Leaf(0.388447),
        Node::Leaf(0.198082),
        Node::Leaf(0.119481),
        Node::Question {
            input: 3,
            threshold: 221.0,
            left: 20,
            right: 21,
        },
        Node::Leaf(0.154189),
        Node::Question {
            input: 14,
            threshold: 240.0,
            left: 22,
            right: 25,
        },
        Node::Question {
            input: 10,
            threshold: 131.0,
            left: 23,
            right: 24,
        },
        Node::Leaf(-0.067818),
        Node::Leaf(-0.376058),
        Node::Leaf(-0.735998),
        Node::Question {
            input: 2,
            threshold: 80.0,
            left: 27,
            right: 54,
        },
        Node::Question {
            input: 10,
            threshold: 169.0,
            left: 28,
            right: 39,
        },
        Node::Question {
            input: 14,
            threshold: 211.0,
            left: 29,
            right: 34,
        },
        Node::Question {
            input: 2,
            threshold: 76.0,
            left: 30,
            right: 33,
        },
        Node::Question {
            input: 10,
            threshold: 163.0,
            left: 31,
            right: 32,
        },
        Node::Leaf(0.0782631),
        Node::Leaf(-0.198492),
        Node::Leaf(0.281932),
        Node::Question {
            input: 14,
            threshold: 240.0,
            left: 35,
            right: 38,
        },
        Node::Question {
            input: 2,
            threshold: 75.0,
            left: 36,
            right: 37,
        },
        Node::Leaf(0.44763),
        Node::Leaf(0.141146),
        Node::Leaf(-0.0209658),
        Node::Question {
            input: 14,
            threshold: 220.0,
            left: 40,
            right: 47,
        },
        Node::Question {
            input: 6,
            threshold: 230.0,
            left: 41,
            right: 44,
        },
        Node::Question {
            input: 10,
            threshold: 229.0,
            left: 42,
            right: 43,
        },
        Node::Leaf(-0.033266),
        Node::Leaf(-0.388816),
        Node::Question {
            input: 14,
            threshold: 199.0,
            left: 45,
            right: 46,
        },
        Node::Leaf(-0.114478),
        Node::Leaf(-0.502174),
        Node::Question {
            input: 14,
            threshold: 235.0,
            left: 48,
            right: 51,
        },
        Node::Question {
            input: 10,
            threshold: 172.0,
            left: 49,
            right: 50,
        },
        Node::Leaf(0.383176),
        Node::Leaf(0.0524057),
        Node::Question {
            input: 10,
            threshold: 190.0,
            left: 52,
            right: 53,
        },
        Node::Leaf(-0.228262),
        Node::Leaf(0.01967),
        Node::Question {
            input: 19,
            threshold: 173.0,
            left: 55,
            right: 62,
        },
        Node::Question {
            input: 17,
            threshold: 0.0,
            left: 56,
            right: 61,
        },
        Node::Question {
            input: 19,
            threshold: 135.0,
            left: 57,
            right: 58,
        },
        Node::Leaf(0.0279991),
        Node::Question {
            input: 14,
            threshold: 210.0,
            left: 59,
            right: 60,
        },
        Node::Leaf(-0.0732079),
        Node::Leaf(-0.40239),
        Node::Leaf(0.220031),
        Node::Question {
            input: 10,
            threshold: 151.0,
            left: 63,
            right: 64,
        },
        Node::Leaf(-0.130312),
        Node::Leaf(-0.284706),
    ],
};

const PROTOSS_AGAINST_TERRAN: OpeningTree = OpeningTree {
    kinds: &[160, 157, 164, 154, 155, 163, 166, 162, 165, 172],
    pairs: &[
        (160, 157),
        (160, 164),
        (160, 154),
        (160, 155),
        (160, 163),
        (157, 164),
        (157, 154),
        (157, 155),
        (157, 163),
        (164, 154),
        (164, 155),
        (164, 163),
        (154, 155),
        (154, 163),
        (155, 163),
    ],
    nodes: &[
        Node::Question {
            input: 7,
            threshold: 240.0,
            left: 1,
            right: 4,
        },
        Node::Question {
            input: 14,
            threshold: 163.0,
            left: 2,
            right: 3,
        },
        Node::Leaf(0.240535),
        Node::Leaf(0.509614),
        Node::Question {
            input: 22,
            threshold: 239.0,
            left: 5,
            right: 8,
        },
        Node::Question {
            input: 2,
            threshold: 78.0,
            left: 6,
            right: 7,
        },
        Node::Leaf(0.425311),
        Node::Leaf(0.114794),
        Node::Question {
            input: 6,
            threshold: 121.0,
            left: 9,
            right: 24,
        },
        Node::Question {
            input: 10,
            threshold: 120.0,
            left: 10,
            right: 17,
        },
        Node::Question {
            input: 14,
            threshold: 237.0,
            left: 11,
            right: 16,
        },
        Node::Question {
            input: 14,
            threshold: 186.0,
            left: 12,
            right: 15,
        },
        Node::Question {
            input: 6,
            threshold: 97.0,
            left: 13,
            right: 14,
        },
        Node::Leaf(-0.0760401),
        Node::Leaf(0.153781),
        Node::Leaf(-0.1378),
        Node::Leaf(0.0543854),
        Node::Question {
            input: 10,
            threshold: 148.0,
            left: 18,
            right: 23,
        },
        Node::Question {
            input: 14,
            threshold: 237.0,
            left: 19,
            right: 20,
        },
        Node::Leaf(-0.257608),
        Node::Question {
            input: 10,
            threshold: 123.0,
            left: 21,
            right: 22,
        },
        Node::Leaf(0.0363261),
        Node::Leaf(-0.206166),
        Node::Leaf(-0.0112144),
        Node::Question {
            input: 6,
            threshold: 139.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(0.173469),
        Node::Question {
            input: 14,
            threshold: 106.0,
            left: 27,
            right: 28,
        },
        Node::Leaf(0.18344),
        Node::Leaf(-0.056818),
    ],
};

const TERRAN_AGAINST_PROTOSS: OpeningTree = OpeningTree {
    kinds: &[111, 110, 113, 120, 106, 125, 122, 114, 112],
    pairs: &[
        (111, 110),
        (111, 113),
        (111, 120),
        (111, 106),
        (111, 125),
        (110, 113),
        (110, 120),
        (110, 106),
        (110, 125),
        (113, 120),
        (113, 106),
        (113, 125),
        (120, 106),
        (120, 125),
        (106, 125),
    ],
    nodes: &[
        Node::Question {
            input: 10,
            threshold: 155.0,
            left: 1,
            right: 10,
        },
        Node::Question {
            input: 10,
            threshold: 150.0,
            left: 2,
            right: 7,
        },
        Node::Question {
            input: 22,
            threshold: 213.0,
            left: 3,
            right: 4,
        },
        Node::Leaf(0.00873793),
        Node::Question {
            input: 11,
            threshold: 202.0,
            left: 5,
            right: 6,
        },
        Node::Leaf(0.476415),
        Node::Leaf(0.204058),
        Node::Question {
            input: 14,
            threshold: 236.0,
            left: 8,
            right: 9,
        },
        Node::Leaf(0.0846328),
        Node::Leaf(-0.0776997),
        Node::Question {
            input: 10,
            threshold: 236.0,
            left: 11,
            right: 30,
        },
        Node::Question {
            input: 43,
            threshold: 0.0,
            left: 12,
            right: 23,
        },
        Node::Question {
            input: 22,
            threshold: 217.0,
            left: 13,
            right: 22,
        },
        Node::Question {
            input: 22,
            threshold: 179.0,
            left: 14,
            right: 15,
        },
        Node::Leaf(-0.104269),
        Node::Question {
            input: 10,
            threshold: 216.0,
            left: 16,
            right: 17,
        },
        Node::Leaf(0.294512),
        Node::Question {
            input: 6,
            threshold: 172.0,
            left: 18,
            right: 21,
        },
        Node::Question {
            input: 10,
            threshold: 227.0,
            left: 19,
            right: 20,
        },
        Node::Leaf(0.12686),
        Node::Leaf(-0.219511),
        Node::Leaf(0.300205),
        Node::Leaf(-0.161237),
        Node::Question {
            input: 14,
            threshold: 233.0,
            left: 24,
            right: 27,
        },
        Node::Question {
            input: 10,
            threshold: 161.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(0.0536235),
        Node::Leaf(-0.213421),
        Node::Question {
            input: 2,
            threshold: 91.0,
            left: 28,
            right: 29,
        },
        Node::Leaf(-0.258528),
        Node::Leaf(-0.47637),
        Node::Question {
            input: 21,
            threshold: 0.0,
            left: 31,
            right: 38,
        },
        Node::Question {
            input: 2,
            threshold: 96.0,
            left: 32,
            right: 37,
        },
        Node::Question {
            input: 6,
            threshold: 175.0,
            left: 33,
            right: 34,
        },
        Node::Leaf(-0.691373),
        Node::Question {
            input: 6,
            threshold: 203.0,
            left: 35,
            right: 36,
        },
        Node::Leaf(-0.22336),
        Node::Leaf(-0.586286),
        Node::Leaf(-0.941991),
        Node::Leaf(-0.0375315),
    ],
};

const TERRAN_AGAINST_TERRAN: OpeningTree = OpeningTree {
    kinds: &[111, 110, 113, 106, 120, 125, 114, 123],
    pairs: &[
        (111, 110),
        (111, 113),
        (111, 106),
        (111, 120),
        (111, 125),
        (110, 113),
        (110, 106),
        (110, 120),
        (110, 125),
        (113, 106),
        (113, 120),
        (113, 125),
        (106, 120),
        (106, 125),
        (120, 125),
    ],
    nodes: &[
        Node::Question {
            input: 10,
            threshold: 146.0,
            left: 1,
            right: 4,
        },
        Node::Question {
            input: 14,
            threshold: 298.0,
            left: 2,
            right: 3,
        },
        Node::Leaf(0.175282),
        Node::Leaf(0.670636),
        Node::Question {
            input: 11,
            threshold: 242.0,
            left: 5,
            right: 6,
        },
        Node::Leaf(0.0619979),
        Node::Question {
            input: 7,
            threshold: 298.0,
            left: 7,
            right: 16,
        },
        Node::Question {
            input: 18,
            threshold: 266.0,
            left: 8,
            right: 13,
        },
        Node::Question {
            input: 10,
            threshold: 207.0,
            left: 9,
            right: 12,
        },
        Node::Question {
            input: 26,
            threshold: 256.0,
            left: 10,
            right: 11,
        },
        Node::Leaf(0.393675),
        Node::Leaf(-0.0155472),
        Node::Leaf(0.487305),
        Node::Question {
            input: 6,
            threshold: 160.0,
            left: 14,
            right: 15,
        },
        Node::Leaf(-0.203327),
        Node::Leaf(0.138641),
        Node::Question {
            input: 10,
            threshold: 226.0,
            left: 17,
            right: 28,
        },
        Node::Question {
            input: 26,
            threshold: 235.0,
            left: 18,
            right: 19,
        },
        Node::Leaf(0.0522933),
        Node::Question {
            input: 14,
            threshold: 197.0,
            left: 20,
            right: 23,
        },
        Node::Question {
            input: 11,
            threshold: 256.0,
            left: 21,
            right: 22,
        },
        Node::Leaf(0.16641),
        Node::Leaf(-0.202761),
        Node::Question {
            input: 10,
            threshold: 154.0,
            left: 24,
            right: 27,
        },
        Node::Question {
            input: 14,
            threshold: 212.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(-0.219589),
        Node::Leaf(0.00810908),
        Node::Leaf(-0.295888),
        Node::Leaf(-0.451842),
    ],
};

const PROTOSS_AGAINST_PROTOSS: OpeningTree = OpeningTree {
    kinds: &[160, 157, 164, 155, 154, 166, 172, 163, 162, 165],
    pairs: &[
        (160, 157),
        (160, 164),
        (160, 155),
        (160, 154),
        (160, 166),
        (157, 164),
        (157, 155),
        (157, 154),
        (157, 166),
        (164, 155),
        (164, 154),
        (164, 166),
        (155, 154),
        (155, 166),
        (154, 166),
    ],
    nodes: &[
        Node::Question {
            input: 2,
            threshold: 77.0,
            left: 1,
            right: 12,
        },
        Node::Question {
            input: 3,
            threshold: 228.0,
            left: 2,
            right: 7,
        },
        Node::Question {
            input: 22,
            threshold: 239.0,
            left: 3,
            right: 4,
        },
        Node::Leaf(-0.028844),
        Node::Question {
            input: 10,
            threshold: 190.0,
            left: 5,
            right: 6,
        },
        Node::Leaf(0.13039),
        Node::Leaf(0.352505),
        Node::Question {
            input: 30,
            threshold: 198.0,
            left: 8,
            right: 9,
        },
        Node::Leaf(0.217778),
        Node::Question {
            input: 53,
            threshold: 0.0,
            left: 10,
            right: 11,
        },
        Node::Leaf(-0.0972773),
        Node::Leaf(0.0320671),
        Node::Question {
            input: 3,
            threshold: 155.0,
            left: 13,
            right: 14,
        },
        Node::Leaf(0.0176638),
        Node::Question {
            input: 2,
            threshold: 238.0,
            left: 15,
            right: 22,
        },
        Node::Question {
            input: 6,
            threshold: 190.0,
            left: 16,
            right: 19,
        },
        Node::Question {
            input: 2,
            threshold: 79.0,
            left: 17,
            right: 18,
        },
        Node::Leaf(-0.136618),
        Node::Leaf(-0.335316),
        Node::Question {
            input: 10,
            threshold: 238.0,
            left: 20,
            right: 21,
        },
        Node::Leaf(0.315268),
        Node::Leaf(-0.0879846),
        Node::Leaf(-0.678252),
    ],
};

const ZERG_AGAINST_ZERG: OpeningTree = OpeningTree {
    kinds: &[142, 149, 132, 131, 141, 146],
    pairs: &[
        (142, 149),
        (142, 132),
        (142, 131),
        (142, 141),
        (142, 146),
        (149, 132),
        (149, 131),
        (149, 141),
        (149, 146),
        (132, 131),
        (132, 141),
        (132, 146),
        (131, 141),
        (131, 146),
        (141, 146),
    ],
    nodes: &[
        Node::Question {
            input: 14,
            threshold: 130.0,
            left: 1,
            right: 14,
        },
        Node::Question {
            input: 6,
            threshold: 126.0,
            left: 2,
            right: 13,
        },
        Node::Question {
            input: 22,
            threshold: 186.0,
            left: 3,
            right: 4,
        },
        Node::Leaf(-0.311539),
        Node::Question {
            input: 16,
            threshold: 0.0,
            left: 5,
            right: 12,
        },
        Node::Question {
            input: 10,
            threshold: 184.0,
            left: 6,
            right: 9,
        },
        Node::Question {
            input: 14,
            threshold: 127.0,
            left: 7,
            right: 8,
        },
        Node::Leaf(0.153769),
        Node::Leaf(-0.0617363),
        Node::Question {
            input: 2,
            threshold: 91.0,
            left: 10,
            right: 11,
        },
        Node::Leaf(0.302019),
        Node::Leaf(0.0851127),
        Node::Leaf(0.260759),
        Node::Leaf(-0.135978),
        Node::Question {
            input: 10,
            threshold: 130.0,
            left: 15,
            right: 16,
        },
        Node::Leaf(0.175839),
        Node::Question {
            input: 6,
            threshold: 82.0,
            left: 17,
            right: 24,
        },
        Node::Question {
            input: 14,
            threshold: 177.0,
            left: 18,
            right: 19,
        },
        Node::Leaf(0.144253),
        Node::Question {
            input: 10,
            threshold: 154.0,
            left: 20,
            right: 23,
        },
        Node::Question {
            input: 18,
            threshold: 204.0,
            left: 21,
            right: 22,
        },
        Node::Leaf(-0.155368),
        Node::Leaf(0.0578143),
        Node::Leaf(-0.185817),
        Node::Question {
            input: 2,
            threshold: 79.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(-0.390909),
        Node::Leaf(-0.146182),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    const POOL: u16 = 142;
    const HATCHERY: u16 = 131;

    fn started(frame: u32, unit_id: u16, tile: (i32, i32)) -> Started {
        Started {
            frame,
            unit_id,
            tile,
        }
    }

    const TREE: OpeningTree = OpeningTree {
        kinds: &[POOL, HATCHERY],
        pairs: &[(POOL, HATCHERY)],
        nodes: &[
            // Pool before Hatchery?
            Node::Question {
                input: 8,
                threshold: 0.0,
                left: 1,
                right: 2,
            },
            Node::Leaf(-0.1),
            // A Pool started by 1:40?
            Node::Question {
                input: 2,
                threshold: 100.0,
                left: 3,
                right: 4,
            },
            Node::Leaf(0.3),
            Node::Leaf(0.05),
        ],
    };

    #[test]
    fn an_openings_inputs_are_each_kinds_count_proxy_and_first_two_starts_then_its_pairs() {
        let own = (10, 10);
        let theirs = (100, 100);
        let opening = [
            // 1:39 and 1:41, the second a proxy: only the first's place counts.
            started(2352, POOL, (11, 12)),
            started(2400, POOL, (90, 90)),
            started(3000, HATCHERY, (60, 60)),
            // Past the cut.
            started(6000, HATCHERY, (20, 20)),
        ];
        assert_eq!(
            TREE.inputs(&opening, own, theirs, 5714),
            [2.0, 0.0, 99.0, 101.0, 1.0, 1.0, 126.0, NEVER, 1.0]
        );
        assert_eq!(TREE.value(&opening, own, theirs, 5714), 0.3);
        assert_eq!(
            TREE.inputs(&[], own, theirs, 5714),
            [0.0, 0.0, NEVER, NEVER, 0.0, 0.0, NEVER, NEVER, 0.0]
        );
        assert_eq!(TREE.value(&[], own, theirs, 5714), -0.1);
    }

    #[test]
    fn every_tree_asks_only_about_its_own_inputs() {
        let races = [RaceView::Zerg, RaceView::Terran, RaceView::Protoss];
        for race in races {
            for opponent in races {
                let tree = tree(race, opponent).unwrap();
                let inputs = 4 * tree.kinds.len() + tree.pairs.len();
                assert!(!tree.nodes.is_empty(), "{race:?} against {opponent:?}");
                for node in tree.nodes {
                    if let Node::Question {
                        input, left, right, ..
                    } = node
                    {
                        assert!((*input as usize) < inputs, "{race:?} against {opponent:?}");
                        assert!((*left as usize) < tree.nodes.len());
                        assert!((*right as usize) < tree.nodes.len());
                    }
                }
                for (earlier, later) in tree.pairs {
                    assert!(tree.kinds.contains(earlier) && tree.kinds.contains(later));
                }
            }
        }
    }

    #[test]
    fn a_frame_is_read_in_rounded_seconds() {
        // 24 frames is 1.008 seconds, 2352 is 98.784.
        assert_eq!(seconds(24), 1.0);
        assert_eq!(seconds(2352), 99.0);
        assert_eq!(seconds(5712), 240.0);
    }
}
