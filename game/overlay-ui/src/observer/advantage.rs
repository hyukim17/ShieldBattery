//! Who is ahead in a one-on-one game, read as each player's chance of winning it.
//!
//! A player's standing is one number, their score: what everything they own and are making cost,
//! less what they started the game with, with gas at half the worth of minerals, plus half their
//! unspent bank and a fifth of a mineral for every tile of the map they can see. That is what they
//! have mined less what they have lost, with banked money counted at half. Money banked is worth less than money spent, because it has
//! not yet become anything that mines or fights; sight is worth something of its own, because a
//! player who sees the map can act on it before the other side knows there is anything to act on.
//!
//! Two scores become a chance of winning through the gap between them, scaled by the three-quarter
//! power of their sum: a lead of a few hundred minerals decides an opening and is a rounding error
//! twenty minutes in, and scaling by the sum itself would undo too much of that. The scaled gap is
//! then read against the gap at which each matchup is even, since the races are not equally served
//! by a given score, and turned into a chance by a logistic curve.
//!
//! Every constant here is a logistic fit of who won against these readings, taken from
//! ShieldBattery's one-on-one games between four and ten minutes in. Nothing here holds for a game
//! with more than two players, which is why only a one-on-one is read at all.

use crate::observer::RaceView;

/// What a tile of the map in a player's sight is worth to their score.
const TILE_SEEN_WORTH: f32 = 0.2;

/// How much of a player's unspent bank counts toward their score.
const BANK_WORTH: f32 = 0.5;

/// The power of the two scores' sum that the gap between them is divided by.
const SIZE_POWER: f32 = 0.75;

/// How steeply a scaled gap, past the matchup's even one, turns into a chance of winning.
const SLOPE: f32 = 1.94;

/// How far into a game its reading begins, in seconds. Before then both players are still in their
/// opening, which the score says next to nothing about: who wins a game is a coin flip by its score
/// at two minutes, and barely better at three. Nothing is read before this, rather than a chance
/// that would look like a finding.
pub const READ_FROM_SECS: u32 = 240;

/// What a player of each race starts the game with, valued the way the score values it: four
/// workers and a town hall, and for a zerg an overlord too, whose hatchery is valued with the drone
/// every other zerg building is made of; and the 50 minerals every player starts with. A score
/// counts what was mined less what was lost, and none of this was mined.
///
/// What a player has mined, less what they have lost, is everything they own and have banked less
/// what they started with: every mineral and gas they ever had is one of the three. So a score is
/// read off what is on the board, which is all a running game shows of it.
fn starting_worth(race: RaceView) -> Option<f32> {
    const STARTING_MINERALS: f32 = 50.0;
    match race {
        RaceView::Zerg => Some(4.0 * 50.0 + 350.0 + 100.0 + STARTING_MINERALS),
        RaceView::Terran | RaceView::Protoss => Some(4.0 * 50.0 + 400.0 + STARTING_MINERALS),
        RaceView::Random => None,
    }
}

/// A player's score.
///
/// `owned` is what everything they own cost, all told: every unit and building standing or being
/// made, an egg as what hatches from it, a building partway through a morph as what it becomes,
/// every unit paid for in a queue, and every upgrade and technology researched or underway. `bank`
/// is what they have not spent. Both are in minerals, with gas counted at half. `None` for a race
/// not yet known, whose starting units are not either.
pub fn score(race: RaceView, owned: f32, bank: f32, tiles_seen: u32) -> Option<f32> {
    Some(owned - starting_worth(race)? + BANK_WORTH * bank + TILE_SEEN_WORTH * tiles_seen as f32)
}

/// The scaled gap at which a player of `race` facing one of `opponent` wins half their games:
/// positive where the race needs to be ahead on score to be even, negative where it can afford to
/// be behind. `None` while either race is still a random pick.
fn even_gap(race: RaceView, opponent: RaceView) -> Option<f32> {
    use RaceView::*;
    let gap = match (race, opponent) {
        (Random, _) | (_, Random) => return None,
        (Zerg, Zerg) | (Terran, Terran) | (Protoss, Protoss) => 0.0,
        (Zerg, Terran) => 0.21,
        (Zerg, Protoss) => -0.31,
        (Protoss, Terran) => 0.47,
        (Terran, Zerg) => -0.21,
        (Protoss, Zerg) => 0.31,
        (Terran, Protoss) => -0.47,
    };
    Some(gap)
}

/// The chance, from 0 to 1, that a player of `race` on `score` beats one of `opponent` on
/// `opponent_score`.
///
/// `None` while either race is a random pick still to resolve, or where the two scores do not add
/// up to anything to measure a gap against, which only a game in its first seconds comes near.
pub fn win_chance(
    race: RaceView,
    score: f32,
    opponent: RaceView,
    opponent_score: f32,
) -> Option<f32> {
    let total = score + opponent_score;
    if total <= 0.0 {
        return None;
    }
    let gap = (score - opponent_score) / total.powf(SIZE_POWER);
    let past_even = gap - even_gap(race, opponent)?;
    Some(1.0 / (1.0 + (-SLOPE * past_even).exp()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(left: f32, right: f32) -> bool {
        (left - right).abs() < 1e-5
    }

    #[test]
    fn a_score_counts_what_was_paid_for_half_the_bank_and_the_sight() {
        // A terran who has mined nothing and built nothing, on the 50 they began with and seeing 400
        // tiles: half of a bank they were given counts against them, and their sight for them.
        assert_eq!(score(RaceView::Terran, 600.0, 50.0, 400), Some(55.0));
        // A zerg's start is worth more, an overlord and a drone's worth of hatchery more.
        assert_eq!(score(RaceView::Zerg, 650.0, 50.0, 0), Some(-25.0));
        assert_eq!(score(RaceView::Random, 650.0, 0.0, 0), None);
    }

    #[test]
    fn a_mirror_on_equal_scores_is_even() {
        for race in [RaceView::Zerg, RaceView::Terran, RaceView::Protoss] {
            assert_eq!(win_chance(race, 4000.0, race, 4000.0), Some(0.5));
        }
    }

    #[test]
    fn the_two_players_chances_add_up_to_certainty() {
        let races = [RaceView::Zerg, RaceView::Terran, RaceView::Protoss];
        for race in races {
            for opponent in races {
                let one = win_chance(race, 5200.0, opponent, 4700.0).unwrap();
                let other = win_chance(opponent, 4700.0, race, 5200.0).unwrap();
                assert!(
                    close(one + other, 1.0),
                    "{race:?} v {opponent:?}: {one} + {other}"
                );
            }
        }
    }

    #[test]
    fn a_zerg_needs_to_be_ahead_of_a_terran_to_be_even() {
        let total: f32 = 9000.0;
        let lead = 0.21 * total.powf(SIZE_POWER);
        let zerg = (total + lead) / 2.0;
        let terran = (total - lead) / 2.0;
        let even = win_chance(RaceView::Zerg, zerg, RaceView::Terran, terran).unwrap();
        assert!(close(even, 0.5), "{even}");
        assert!(win_chance(RaceView::Zerg, 4500.0, RaceView::Terran, 4500.0).unwrap() < 0.5);
    }

    #[test]
    fn a_lead_counts_for_less_as_the_game_grows() {
        let early = win_chance(RaceView::Protoss, 2700.0, RaceView::Protoss, 2300.0).unwrap();
        let late = win_chance(RaceView::Protoss, 10_200.0, RaceView::Protoss, 9800.0).unwrap();
        assert!(early > late && late > 0.5, "{early} then {late}");
    }

    #[test]
    fn a_scaled_lead_of_a_half_is_about_three_in_four() {
        let total: f32 = 8000.0;
        let lead = 0.5 * total.powf(SIZE_POWER);
        let chance = win_chance(
            RaceView::Terran,
            (total + lead) / 2.0,
            RaceView::Terran,
            (total - lead) / 2.0,
        )
        .unwrap();
        assert!(close(chance, 1.0 / (1.0 + (-0.97f32).exp())), "{chance}");
    }

    #[test]
    fn nothing_is_read_for_a_random_pick_or_an_empty_game() {
        assert_eq!(
            win_chance(RaceView::Random, 100.0, RaceView::Zerg, 100.0),
            None
        );
        assert_eq!(win_chance(RaceView::Zerg, 0.0, RaceView::Zerg, 0.0), None);
    }
}
