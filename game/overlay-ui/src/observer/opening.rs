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
        Node::Leaf(0.456677),
        Node::Leaf(0.0995307),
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
        Node::Leaf(-0.177884),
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
        Node::Leaf(0.531934),
        Node::Question {
            input: 14,
            threshold: 209.0,
            left: 12,
            right: 13,
        },
        Node::Leaf(0.0753313),
        Node::Leaf(0.470535),
        Node::Leaf(0.160889),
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
        Node::Leaf(0.42799),
        Node::Leaf(0.0876185),
        Node::Leaf(-0.0560811),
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
        Node::Leaf(0.0573111),
        Node::Question {
            input: 11,
            threshold: 234.0,
            left: 24,
            right: 25,
        },
        Node::Leaf(0.0426814),
        Node::Question {
            input: 14,
            threshold: 188.0,
            left: 26,
            right: 27,
        },
        Node::Leaf(-0.130431),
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
        Node::Leaf(-0.325943),
        Node::Leaf(0.00405531),
        Node::Leaf(0.10823),
        Node::Leaf(-0.222347),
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
            input: 38,
            threshold: 240.0,
            left: 22,
            right: 23,
        },
        Node::Leaf(0.306807),
        Node::Leaf(0.00189871),
        Node::Question {
            input: 2,
            threshold: 78.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(-0.445231),
        Node::Question {
            input: 10,
            threshold: 239.0,
            left: 27,
            right: 28,
        },
        Node::Leaf(-0.365297),
        Node::Leaf(0.00719056),
        Node::Question {
            input: 30,
            threshold: 229.0,
            left: 30,
            right: 31,
        },
        Node::Leaf(0.384206),
        Node::Question {
            input: 2,
            threshold: 57.0,
            left: 32,
            right: 33,
        },
        Node::Leaf(0.286072),
        Node::Question {
            input: 10,
            threshold: 180.0,
            left: 34,
            right: 35,
        },
        Node::Leaf(0.256041),
        Node::Leaf(-0.120286),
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
            input: 18,
            threshold: 240.0,
            left: 7,
            right: 8,
        },
        Node::Leaf(0.0305146),
        Node::Leaf(0.293606),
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
        Node::Leaf(0.219764),
        Node::Leaf(-0.0232807),
        Node::Question {
            input: 10,
            threshold: 134.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(0.0382034),
        Node::Question {
            input: 7,
            threshold: 188.0,
            left: 27,
            right: 28,
        },
        Node::Leaf(-0.0900329),
        Node::Leaf(-0.308058),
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
        Node::Leaf(0.143231),
        Node::Leaf(-0.146668),
        Node::Question {
            input: 7,
            threshold: 239.0,
            left: 37,
            right: 38,
        },
        Node::Leaf(-0.316035),
        Node::Leaf(-0.761502),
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
            input: 20,
            threshold: 0.0,
            left: 2,
            right: 9,
        },
        Node::Question {
            input: 3,
            threshold: 221.0,
            left: 3,
            right: 4,
        },
        Node::Leaf(0.154189),
        Node::Question {
            input: 14,
            threshold: 240.0,
            left: 5,
            right: 8,
        },
        Node::Question {
            input: 10,
            threshold: 131.0,
            left: 6,
            right: 7,
        },
        Node::Leaf(-0.067818),
        Node::Leaf(-0.376058),
        Node::Leaf(-0.735998),
        Node::Question {
            input: 10,
            threshold: 111.0,
            left: 10,
            right: 13,
        },
        Node::Question {
            input: 15,
            threshold: 240.0,
            left: 11,
            right: 12,
        },
        Node::Leaf(0.609481),
        Node::Leaf(0.320701),
        Node::Question {
            input: 6,
            threshold: 90.0,
            left: 14,
            right: 17,
        },
        Node::Question {
            input: 10,
            threshold: 132.0,
            left: 15,
            right: 16,
        },
        Node::Leaf(0.131078),
        Node::Leaf(-0.183404),
        Node::Question {
            input: 22,
            threshold: 202.0,
            left: 18,
            right: 19,
        },
        Node::Leaf(-0.0389982),
        Node::Question {
            input: 6,
            threshold: 107.0,
            left: 20,
            right: 25,
        },
        Node::Question {
            input: 10,
            threshold: 126.0,
            left: 21,
            right: 22,
        },
        Node::Leaf(0.515743),
        Node::Question {
            input: 22,
            threshold: 209.0,
            left: 23,
            right: 24,
        },
        Node::Leaf(0.388306),
        Node::Leaf(0.1968),
        Node::Leaf(0.11941),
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
        Node::Leaf(0.0786178),
        Node::Leaf(-0.195904),
        Node::Leaf(0.282142),
        Node::Question {
            input: 12,
            threshold: 0.0,
            left: 35,
            right: 36,
        },
        Node::Leaf(-0.0209537),
        Node::Question {
            input: 2,
            threshold: 75.0,
            left: 37,
            right: 38,
        },
        Node::Leaf(0.447632),
        Node::Leaf(0.141147),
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
        Node::Leaf(-0.0347364),
        Node::Leaf(-0.389488),
        Node::Question {
            input: 14,
            threshold: 199.0,
            left: 45,
            right: 46,
        },
        Node::Leaf(-0.1145),
        Node::Leaf(-0.502211),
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
        Node::Leaf(0.378512),
        Node::Leaf(0.0535922),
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
        Node::Leaf(0.0278845),
        Node::Question {
            input: 14,
            threshold: 210.0,
            left: 59,
            right: 60,
        },
        Node::Leaf(-0.0771003),
        Node::Leaf(-0.403097),
        Node::Leaf(0.21982),
        Node::Question {
            input: 10,
            threshold: 151.0,
            left: 63,
            right: 64,
        },
        Node::Leaf(-0.130284),
        Node::Leaf(-0.284188),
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
        Node::Leaf(-0.0757403),
        Node::Leaf(0.153818),
        Node::Leaf(-0.137885),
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
        Node::Leaf(-0.257601),
        Node::Question {
            input: 10,
            threshold: 123.0,
            left: 21,
            right: 22,
        },
        Node::Leaf(0.0363467),
        Node::Leaf(-0.205946),
        Node::Leaf(-0.0112045),
        Node::Question {
            input: 6,
            threshold: 139.0,
            left: 25,
            right: 26,
        },
        Node::Leaf(0.173466),
        Node::Question {
            input: 14,
            threshold: 106.0,
            left: 27,
            right: 28,
        },
        Node::Leaf(0.18342),
        Node::Leaf(-0.0569449),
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
        Node::Leaf(0.0861099),
        Node::Leaf(-0.083346),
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
        Node::Leaf(-0.105141),
        Node::Question {
            input: 10,
            threshold: 216.0,
            left: 16,
            right: 17,
        },
        Node::Leaf(0.29451),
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
        Node::Leaf(0.300204),
        Node::Leaf(-0.161274),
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
        Node::Leaf(-0.691504),
        Node::Question {
            input: 6,
            threshold: 203.0,
            left: 35,
            right: 36,
        },
        Node::Leaf(-0.223492),
        Node::Leaf(-0.58737),
        Node::Leaf(-0.94033),
        Node::Leaf(-0.0363805),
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
            right: 12,
        },
        Node::Question {
            input: 18,
            threshold: 265.0,
            left: 6,
            right: 7,
        },
        Node::Leaf(0.00940286),
        Node::Question {
            input: 30,
            threshold: 291.0,
            left: 8,
            right: 9,
        },
        Node::Leaf(0.0705657),
        Node::Question {
            input: 6,
            threshold: 99.0,
            left: 10,
            right: 11,
        },
        Node::Leaf(0.506442),
        Node::Leaf(0.133382),
        Node::Question {
            input: 7,
            threshold: 298.0,
            left: 13,
            right: 22,
        },
        Node::Question {
            input: 18,
            threshold: 266.0,
            left: 14,
            right: 19,
        },
        Node::Question {
            input: 10,
            threshold: 207.0,
            left: 15,
            right: 18,
        },
        Node::Question {
            input: 26,
            threshold: 256.0,
            left: 16,
            right: 17,
        },
        Node::Leaf(0.395435),
        Node::Leaf(-0.0150914),
        Node::Leaf(0.487615),
        Node::Question {
            input: 6,
            threshold: 160.0,
            left: 20,
            right: 21,
        },
        Node::Leaf(-0.212998),
        Node::Leaf(0.139211),
        Node::Question {
            input: 10,
            threshold: 226.0,
            left: 23,
            right: 34,
        },
        Node::Question {
            input: 26,
            threshold: 235.0,
            left: 24,
            right: 25,
        },
        Node::Leaf(0.052298),
        Node::Question {
            input: 14,
            threshold: 197.0,
            left: 26,
            right: 29,
        },
        Node::Question {
            input: 11,
            threshold: 256.0,
            left: 27,
            right: 28,
        },
        Node::Leaf(0.16596),
        Node::Leaf(-0.201833),
        Node::Question {
            input: 10,
            threshold: 154.0,
            left: 30,
            right: 33,
        },
        Node::Question {
            input: 14,
            threshold: 212.0,
            left: 31,
            right: 32,
        },
        Node::Leaf(-0.219589),
        Node::Leaf(0.00810908),
        Node::Leaf(-0.295887),
        Node::Leaf(-0.432955),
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
        Node::Leaf(-0.136234),
        Node::Leaf(-0.336104),
        Node::Question {
            input: 10,
            threshold: 238.0,
            left: 20,
            right: 21,
        },
        Node::Leaf(0.311996),
        Node::Leaf(-0.0851757),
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
        Node::Leaf(-0.31398),
        Node::Question {
            input: 18,
            threshold: 240.0,
            left: 5,
            right: 6,
        },
        Node::Leaf(0.260765),
        Node::Question {
            input: 10,
            threshold: 184.0,
            left: 7,
            right: 10,
        },
        Node::Question {
            input: 14,
            threshold: 127.0,
            left: 8,
            right: 9,
        },
        Node::Leaf(0.154647),
        Node::Leaf(-0.0616219),
        Node::Question {
            input: 2,
            threshold: 91.0,
            left: 11,
            right: 12,
        },
        Node::Leaf(0.300858),
        Node::Leaf(0.0850721),
        Node::Leaf(-0.13642),
        Node::Question {
            input: 10,
            threshold: 130.0,
            left: 15,
            right: 16,
        },
        Node::Leaf(0.175839),
        Node::Question {
            input: 6,
            threshold: 78.0,
            left: 17,
            right: 26,
        },
        Node::Question {
            input: 10,
            threshold: 154.0,
            left: 18,
            right: 25,
        },
        Node::Question {
            input: 10,
            threshold: 135.0,
            left: 19,
            right: 20,
        },
        Node::Leaf(-0.132001),
        Node::Question {
            input: 6,
            threshold: 76.0,
            left: 21,
            right: 24,
        },
        Node::Question {
            input: 10,
            threshold: 146.0,
            left: 22,
            right: 23,
        },
        Node::Leaf(0.0976347),
        Node::Leaf(-0.206095),
        Node::Leaf(0.310545),
        Node::Leaf(-0.127752),
        Node::Question {
            input: 14,
            threshold: 176.0,
            left: 27,
            right: 28,
        },
        Node::Leaf(-0.084393),
        Node::Question {
            input: 6,
            threshold: 86.0,
            left: 29,
            right: 30,
        },
        Node::Leaf(-0.194198),
        Node::Leaf(-0.455429),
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
