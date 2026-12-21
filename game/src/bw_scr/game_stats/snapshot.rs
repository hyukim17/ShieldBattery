//! Reading one moment of the game out of BW's memory, for the stats to be worked out from.
//!
//! Everything here is a copy: nothing in a [`GameSnapshot`] points back into the game, so what is
//! done with one is plain arithmetic that a test can feed made-up moments to.

use bw_dat::{Game, TechId, Unit, UnitArray, UnitId, UpgradeId, order};

use super::{MAX_PLAYERS, MapVision, TECH_COUNT, TimelineSubject, UNIT_ID_COUNT, UPGRADE_COUNT};
use crate::bw;
use crate::bw::unit::UnitIterator;
use overlay_ui::observer::advantage;

/// Which of the game's score tables hold the units a player made, and the unit trade.
pub(crate) const SCORE_UNITS_PRODUCED: u8 = 2;
pub(crate) const SCORE_UNITS_LOST: u8 = 3;
pub(crate) const SCORE_UNITS_KILLED: u8 = 4;
/// The score the game gives a player for what they have killed, each kill worth its victim's own
/// destroy score: the trade weighed by what was traded rather than counted. Units only: a building
/// destroyed goes to the razings score instead.
const SCORE_KILLS: u8 = 6;
const SCORE_RAZINGS: u8 = 13;

/// How many selection groups the game keeps per player.
const HOTKEY_GROUPS: usize = 0x12;

/// How many of those groups are the number keys.
///
/// The rest are the selection history SC:R keeps behind the same table; nothing recalls them with a
/// key, so nothing here reports on them.
const NUMBER_KEY_GROUPS: usize = 10;

/// The game as one frame left it.
pub struct GameSnapshot {
    pub frame: u32,
    pub players: [PlayerSnapshot; MAX_PLAYERS],
    /// How many finished units of each kind every player owns, indexed by unit id.
    pub completed_units: Box<[[u32; MAX_PLAYERS]]>,
    /// How many units of each kind every player owns, finished or not, indexed by unit id.
    pub existing_units: Box<[[u32; MAX_PLAYERS]]>,
    pub research: ResearchLevels,
    /// Every town hall that is finished or turning into the next one up.
    pub depots: Vec<DepotSite>,
    /// Every mineral field on the map.
    pub mineral_fields: Vec<MineralField>,
    /// Every other finished building.
    pub buildings: Vec<BuildingSite>,
    /// Every upgrade and technology being researched, and where.
    pub research_sites: Vec<ResearchSite>,
    /// How much of the map each player can see, where the map's flags could be read.
    pub vision: Option<MapVision>,
    /// Every unit alive, sorted by unique id.
    pub roster: Vec<RosterUnit>,
    /// The same units as the advantage reads where armies stand (see [`read_pieces`]).
    pub pieces: Vec<advantage::Piece>,
    /// The structures among the same units, and who has each in sight (see [`read_sightings`]).
    pub sightings: Vec<Sighting>,
    /// Every unit partway through turning into another, and what it is becoming.
    pub morphs: Vec<Morph>,
    /// Every unit paid for in a building's queue that is not a unit yet.
    pub queued: Vec<Queued>,
    /// The second end of every linked pair of Nydus Canals, by unique id: a canal places its exit
    /// for nothing, so a pair was bought once.
    pub nydus_exits: Vec<u32>,
}

/// A unit paid for in a building's, Carrier's or Reaver's queue that is not a unit yet: every one
/// behind the unit in production, and the front one too while production waits (for supply).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Queued {
    pub player: u8,
    /// The unique id of the unit whose queue it is in.
    pub trainer: u32,
    pub unit_id: UnitId,
}

/// A unit partway through turning into another: an egg about to hatch, a lurker egg or a cocoon, or
/// a zerg building morphing into the next one up. The game goes on counting it as what it was until
/// it is done, though what it is becoming was paid for as it started.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Morph {
    pub player: u8,
    pub unique_id: u32,
    /// What the game counts it as until it is done.
    pub from: UnitId,
    pub into: UnitId,
}

/// A real unit alive in the game, wherever it is: out on the map, inside a transport or a bunker,
/// or in a refinery with a load of gas. A unit that is in one moment's roster and not in the next one's
/// has died.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct RosterUnit {
    /// The game's own handle for this one unit, which it keeps through a morph and never gives a
    /// unit that stood before it.
    pub unique_id: u32,
    pub player: u8,
    pub unit_id: UnitId,
    pub completed: bool,
    pub x: i16,
    pub y: i16,
}

/// A structure alive in the game, and which players have it in sight.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Sighting {
    /// The game's own handle for it, as [`RosterUnit::unique_id`].
    pub unique_id: u32,
    pub player: u8,
    /// A bit for each player who has it in sight: the visibility the game works out for every
    /// player and sprite each frame, whatever a replay shows.
    pub seen_by: u8,
}

/// The numbers the game keeps for one player.
#[derive(Clone, Default)]
pub struct PlayerSnapshot {
    /// Everything this player has ever gathered, which only climbs.
    pub gathered_minerals: u32,
    pub gathered_gas: u32,
    /// What they have on hand and not yet spent.
    pub bank_minerals: u32,
    pub bank_gas: u32,
    /// Supply in the units the game shows, not the halved ones it counts in.
    pub supply_used: u32,
    pub units_killed: u32,
    pub units_lost: u32,
    /// What everything they have killed was worth, by the game's own destroy scores.
    pub kills_score: u32,
    /// What every building they have destroyed was worth, the same way.
    pub razings_score: u32,
    pub worker_kills: u32,
    pub worker_losses: u32,
    /// Finished workers with nothing to do.
    pub idle_workers: u32,
    /// Where their game began, in map pixels.
    pub start: (i16, i16),
    /// Whether they have left the game or been beaten. The game takes away what such a player had
    /// all at once, which is no fight.
    pub out: bool,
    /// Their allies, as a mask of player ids, counting only alliances held both ways.
    pub allies: u8,
    /// Their number-key groups, by digit.
    pub control_groups: [Option<GroupReading>; NUMBER_KEY_GROUPS],
}

/// One number-key group's living units, tallied by kind in the order the kinds first appear.
#[derive(Clone, Default)]
pub struct GroupReading {
    pub kinds: Vec<(UnitId, u32)>,
    /// The frame the group was last recalled or bound on, truncated to the width the game keeps it
    /// at, where the game's stamp table could be read.
    pub last_used: Option<u16>,
}

/// Every player's upgrade and technology state.
#[derive(Clone)]
pub struct ResearchLevels {
    pub upgrade_level: [[u8; UPGRADE_COUNT as usize]; MAX_PLAYERS],
    pub upgrade_in_progress: [[bool; UPGRADE_COUNT as usize]; MAX_PLAYERS],
    pub tech_researched: [[bool; TECH_COUNT as usize]; MAX_PLAYERS],
    pub tech_in_progress: [[bool; TECH_COUNT as usize]; MAX_PLAYERS],
}

impl ResearchLevels {
    pub fn new() -> ResearchLevels {
        ResearchLevels {
            upgrade_level: [[0; UPGRADE_COUNT as usize]; MAX_PLAYERS],
            upgrade_in_progress: [[false; UPGRADE_COUNT as usize]; MAX_PLAYERS],
            tech_researched: [[false; TECH_COUNT as usize]; MAX_PLAYERS],
            tech_in_progress: [[false; TECH_COUNT as usize]; MAX_PLAYERS],
        }
    }
}

/// A town hall standing on the map.
#[derive(Copy, Clone)]
pub struct DepotSite {
    pub player: u8,
    /// The game's own handle for this one unit, which stays the same while it lifts off, lands and
    /// morphs, and is never the handle of a unit that stood before it.
    pub unique_id: u32,
    /// What it is. A building turning into the next tier up stays the kind it was until it is done.
    pub unit_id: UnitId,
    pub x: i16,
    pub y: i16,
    pub completed: bool,
    /// Whether it is on the ground rather than lifted off.
    pub landed: bool,
}

/// A mineral field, and what is left to mine in it.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct MineralField {
    pub x: i16,
    pub y: i16,
    pub minerals: u32,
}

/// A building standing on the map.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct BuildingSite {
    pub player: u8,
    pub unit_id: UnitId,
    pub x: i16,
    pub y: i16,
}

/// Research running, and the building it runs in.
#[derive(Copy, Clone)]
pub struct ResearchSite {
    pub player: u8,
    pub subject: TimelineSubject,
    pub x: i16,
    pub y: i16,
}

/// Reads the game as the frame just simulated left it.
///
/// `active_units` is the game's own list, which is walked once: a second walk per measurement would
/// cost as much again for numbers that all come from the same units.
///
/// # Safety
///
/// Must run on BW's thread with a game loaded. `bw_players` must point at the game's player table,
/// with a slot for every player. `hotkey_frames`, where given, must point at the game's own
/// `u16[player][group]` stamp table, which is what the binary analysis resolves it as.
pub unsafe fn read_snapshot(
    game: Game,
    bw_players: *const bw::Player,
    active_units: UnitIterator,
    units: &UnitArray,
    hotkey_frames: Option<*const u16>,
    tile_flags: Option<&[u32]>,
) -> GameSnapshot {
    let mut players: [PlayerSnapshot; MAX_PLAYERS] = Default::default();
    let mut depots = Vec::new();
    let mut mineral_fields = Vec::new();
    let mut buildings = Vec::new();
    let mut research_sites = Vec::new();
    for unit in active_units {
        let id = unit.id();
        let position = unit.position();
        if matches!(
            id,
            bw_dat::unit::MINERAL_FIELD_1
                | bw_dat::unit::MINERAL_FIELD_2
                | bw_dat::unit::MINERAL_FIELD_3
        ) {
            mineral_fields.push(MineralField {
                x: position.x,
                y: position.y,
                minerals: u32::from(unit.resource_amount()),
            });
        }
        let player = unit.player();
        if player as usize >= MAX_PLAYERS {
            continue;
        }
        if id.is_town_hall() && (unit.is_completed() || unit.is_morphing_building()) {
            depots.push(DepotSite {
                player,
                unique_id: units.to_unique_id(unit),
                unit_id: id,
                x: position.x,
                y: position.y,
                completed: unit.is_completed(),
                landed: unit.is_landed_building(),
            });
        }
        if !unit.is_completed() {
            continue;
        }
        if id.is_worker() && is_idle(unit) {
            let idle = &mut players[player as usize].idle_workers;
            *idle = idle.saturating_add(1);
        }
        if !id.is_building() {
            continue;
        }
        if !id.is_town_hall() {
            buildings.push(BuildingSite {
                player,
                unit_id: id,
                x: position.x,
                y: position.y,
            });
        }
        let subjects = [
            unit.tech_in_progress().map(TimelineSubject::Tech),
            unit.upgrade_in_progress().map(TimelineSubject::Upgrade),
        ];
        for subject in subjects.into_iter().flatten() {
            research_sites.push(ResearchSite {
                player,
                subject,
                x: position.x,
                y: position.y,
            });
        }
    }

    let unit_count = UNIT_ID_COUNT.min(UnitId::entry_amount());
    let mut completed_units = vec![[0u32; MAX_PLAYERS]; unit_count as usize].into_boxed_slice();
    let mut existing_units = completed_units.clone();
    for (id, (completed, existing)) in completed_units
        .iter_mut()
        .zip(existing_units.iter_mut())
        .enumerate()
    {
        let unit_id = UnitId(id as u16);
        let worker = unit_id.is_worker();
        for (player, (completed, existing)) in completed.iter_mut().zip(existing).enumerate() {
            *completed = game.completed_count(player as u8, unit_id);
            *existing = game.unit_count(player as u8, unit_id);
            if worker {
                let snapshot = &mut players[player];
                snapshot.worker_kills = snapshot
                    .worker_kills
                    .saturating_add(game.unit_kills(player as u8, unit_id));
                snapshot.worker_losses = snapshot
                    .worker_losses
                    .saturating_add(game.unit_deaths(player as u8, unit_id));
            }
        }
    }

    for (player, snapshot) in players.iter_mut().enumerate() {
        let id = player as u8;
        snapshot.gathered_minerals = bw::gathered_minerals(game, id);
        snapshot.gathered_gas = bw::gathered_gas(game, id);
        snapshot.bank_minerals = game.minerals(id);
        snapshot.bank_gas = game.gas(id);
        snapshot.supply_used = supply_used(game, id);
        snapshot.units_killed = game.score(SCORE_UNITS_KILLED, id);
        snapshot.units_lost = game.score(SCORE_UNITS_LOST, id);
        snapshot.kills_score = game.score(SCORE_KILLS, id);
        snapshot.razings_score = game.score(SCORE_RAZINGS, id);
        snapshot.start = start_position(game, id);
        snapshot.out = unsafe { is_out(game, bw_players, id) };
        snapshot.allies = (0..MAX_PLAYERS as u8)
            .filter(|&other| other != id && game.allied(id, other) && game.allied(other, id))
            .fold(0, |mask, other| mask | 1 << other);
        for (group, reading) in snapshot.control_groups.iter_mut().enumerate() {
            *reading = read_control_group(game, units, player, group).map(|kinds| GroupReading {
                kinds,
                last_used: hotkey_frames
                    .and_then(|frames| unsafe { last_used_frame(frames, player, group) }),
            });
        }
    }

    GameSnapshot {
        frame: game.frame_count(),
        players,
        completed_units,
        existing_units,
        research: read_research(game),
        depots,
        mineral_fields,
        buildings,
        research_sites,
        vision: tile_flags.map(MapVision::read),
        roster: read_roster(units),
        pieces: read_pieces(units),
        sightings: read_sightings(units),
        morphs: read_morphs(units),
        queued: read_queued(units),
        nydus_exits: read_nydus_exits(units),
    }
}

/// Every player's living unit but hallucinations.
///
/// The whole unit array rather than the game's active list, which leaves out units that are only
/// out of sight: loaded into a transport or a bunker, or inside a refinery. A slot is a living unit
/// while it has a sprite and has not been given the order to die. That order is given in the same
/// frame as the game scores a kill, where the dying state the game's own unique-id lookup reads
/// comes only once the order has run, which can be a frame later: a unit killed on a sampling frame
/// would otherwise be one sample late to the kill its killer was already scored for.
/// Hallucinations are left out: one killed is no loss, and one standing near a fight takes no part
/// in it.
fn living_units(units: &UnitArray) -> impl Iterator<Item = Unit> + '_ {
    (0..units.len() as u32)
        .filter_map(move |index| units.get_by_index(index))
        .filter(|unit| unit.sprite().is_some() && unit.order() != order::DIE)
        .filter(|unit| (unit.player() as usize) < MAX_PLAYERS && !unit.is_hallucination())
}

/// The [`living_units`], sorted by unique id.
fn read_roster(units: &UnitArray) -> Vec<RosterUnit> {
    let mut roster = living_units(units)
        .map(|unit| {
            let position = unit.position();
            RosterUnit {
                unique_id: units.to_unique_id(unit),
                player: unit.player(),
                unit_id: unit.id(),
                completed: unit.is_completed() || unit.is_morphing_building(),
                x: position.x,
                y: position.y,
            }
        })
        .collect::<Vec<_>>();
    roster.sort_unstable_by_key(|unit| unit.unique_id);
    roster
}

/// The [`living_units`] as [`advantage::armies`] reads them: each standing where the transport or
/// bunker it is loaded in stands, whose position a loaded unit's own no longer follows.
fn read_pieces(units: &UnitArray) -> Vec<advantage::Piece> {
    living_units(units)
        .map(|unit| {
            let stands = match unit.in_transport() {
                true => unit.related().unwrap_or(unit),
                false => unit,
            };
            let position = stands.position();
            advantage::Piece {
                player: unit.player(),
                unit_id: unit.id().0,
                completed: unit.is_completed(),
                airborne: unit.is_air(),
                tile: (
                    i32::from(position.x).div_euclid(32),
                    i32::from(position.y).div_euclid(32),
                ),
                supply: unit.id().supply_cost(),
                in_bunker: unit.in_bunker(),
            }
        })
        .collect()
}

/// The [`living_units`] that are structures, each with the players who have it in sight.
fn read_sightings(units: &UnitArray) -> Vec<Sighting> {
    living_units(units)
        .filter(|unit| unit.id().0 >= advantage::FIRST_BUILDING)
        .map(|unit| Sighting {
            unique_id: units.to_unique_id(unit),
            player: unit.player(),
            seen_by: unit.sprite().map_or(0, |sprite| sprite.visibility_mask()),
        })
        .collect()
}

/// Every unit partway through turning into another, with what it is becoming, out of the
/// [`living_units`].
fn read_morphs(units: &UnitArray) -> Vec<Morph> {
    living_units(units)
        .filter(|unit| {
            matches!(
                unit.id(),
                bw_dat::unit::EGG | bw_dat::unit::LURKER_EGG | bw_dat::unit::COCOON
            ) || unit.is_morphing_building()
        })
        .filter_map(|unit| {
            Some(Morph {
                player: unit.player(),
                unique_id: units.to_unique_id(unit),
                from: unit.id(),
                into: unit.first_queued_unit()?,
            })
        })
        .collect()
}

/// How many entries a unit's build queue holds.
const BUILD_QUEUE_LEN: u8 = 5;

/// Every unit paid for in a queue that is not a unit yet, out of the [`living_units`]. Only
/// finished buildings, Carriers and Reavers train from a queue: a worker's queue holds the building
/// it is on its way to place, which is paid for once placed.
fn read_queued(units: &UnitArray) -> Vec<Queued> {
    let mut queued = Vec::new();
    let trainers = living_units(units).filter(|unit| {
        unit.is_completed()
            && (unit.id().is_building()
                || matches!(unit.id(), bw_dat::unit::CARRIER | bw_dat::unit::REAVER))
    });
    for unit in trainers {
        // The front of the queue is a unit from the moment it starts, unfinished, and in the
        // roster with the rest; until then it is only paid for.
        let first = match unit.currently_building() {
            Some(_) => 1,
            None => 0,
        };
        for slot in first..BUILD_QUEUE_LEN {
            if let Some(unit_id) = unit.nth_queued_unit(slot) {
                queued.push(Queued {
                    player: unit.player(),
                    trainer: units.to_unique_id(unit),
                    unit_id,
                });
            }
        }
    }
    queued
}

/// The second end of every linked pair of Nydus Canals, by unique id: of the two, the one with the
/// higher id. Which end of a pair goes free makes no difference to what the pair is worth.
fn read_nydus_exits(units: &UnitArray) -> Vec<u32> {
    (0..units.len() as u32)
        .filter_map(|index| units.get_by_index(index))
        .filter(|unit| unit.sprite().is_some() && unit.order() != order::DIE)
        .filter_map(|unit| {
            let other = unit.nydus_linked()?;
            let (own, linked) = (units.to_unique_id(unit), units.to_unique_id(other));
            (linked > own).then_some(linked)
        })
        .collect()
}

/// Every player's upgrade levels and researched technologies, and which of each are underway.
fn read_research(game: Game) -> ResearchLevels {
    let mut research = ResearchLevels::new();
    for id in 0..UPGRADE_COUNT.min(UpgradeId::entry_amount()) {
        let upgrade = UpgradeId(id as u16);
        for player in 0..MAX_PLAYERS {
            research.upgrade_level[player][id as usize] = game.upgrade_level(player as u8, upgrade);
            research.upgrade_in_progress[player][id as usize] =
                game.upgrade_in_progress(player as u8, upgrade);
        }
    }
    for id in 0..TECH_COUNT.min(TechId::entry_amount()) {
        let tech = TechId(id as u16);
        for player in 0..MAX_PLAYERS {
            research.tech_researched[player][id as usize] =
                game.tech_researched(player as u8, tech);
            research.tech_in_progress[player][id as usize] =
                game.tech_in_progress(player as u8, tech);
        }
    }
    research
}

/// The living units on one of a player's number keys, in the group's order: what recalling it would
/// select.
pub fn control_group_units(game: Game, units: &UnitArray, player: u8, group: u8) -> Vec<Unit> {
    let Some(ids) = (unsafe {
        (**game)
            .selection_hotkeys
            .get(player as usize)
            .and_then(|groups| groups.get(group as usize))
            .copied()
    }) else {
        return Vec::new();
    };
    // Zero is the game's own end of the group rather than a unit it failed to find.
    let stored = ids.iter().take_while(|&&id| id != 0);
    // The game's own recall: a group stored with more than one unit leaves out what can only be
    // selected alone (an egg, a building), and what is out of sight inside something or no longer
    // the player's. Counted as stored, so a group whose other units have died still leaves out
    // its egg.
    let alone = stored.clone().count() <= 1;
    stored
        .filter_map(|&id| units.get_by_unique_id(id))
        .filter(|unit| {
            !unit.is_hidden()
                && unit.player() == player
                && (alone || unsafe { crate::bw_scr::can_be_group_selected(**unit) })
        })
        .collect()
}

/// Tallies one of a player's selection groups by kind, or `None` for a group with nothing living on
/// it.
///
/// The game stores unique unit ids rather than pointers, so an id that no longer resolves is a unit
/// that has died and is simply not counted: the count is what recalling the group would select.
fn read_control_group(
    game: Game,
    units: &UnitArray,
    player: usize,
    group: usize,
) -> Option<Vec<(UnitId, u32)>> {
    let ids = unsafe { *(**game).selection_hotkeys.get(player)?.get(group)? };
    let mut tally: Vec<(UnitId, u32)> = Vec::new();
    for id in ids {
        // Zero is the game's own end of the group rather than a unit it failed to find.
        if id == 0 {
            break;
        }
        let Some(unit) = units.get_by_unique_id(id) else {
            continue;
        };
        let unit_id = unit.id();
        match tally.iter_mut().find(|(kind, _)| *kind == unit_id) {
            Some(entry) => entry.1 += 1,
            None => tally.push((unit_id, 1)),
        }
    }
    (!tally.is_empty()).then_some(tally)
}

/// The frame a group was last written on, read out of the table the game keeps it in.
///
/// # Safety
///
/// `frames` must point at the game's own `u16[player][group]` stamp table, which is what the binary
/// analysis resolves it as.
unsafe fn last_used_frame(frames: *const u16, player: usize, group: usize) -> Option<u16> {
    if frames.is_null() || player >= MAX_PLAYERS || group >= HOTKEY_GROUPS {
        return None;
    }
    unsafe { Some(frames.add(player * HOTKEY_GROUPS + group).read_unaligned()) }
}

/// Whether a worker has nothing to do.
///
/// These are the orders a unit sits in while it waits to be told something. A worker mining, moving,
/// building or repairing is in an order of its own, so anything left here is a worker earning
/// nothing.
fn is_idle(unit: Unit) -> bool {
    matches!(
        unit.order(),
        order::NOTHING | order::STOP | order::GUARD | order::PLAYER_GUARD
    )
}

/// Supply in the units the game shows, summed over the three races' tables.
///
/// Summed rather than read off the player's own race, because a player can end up owning units of
/// another race — a mind-controlled dropship, a map that hands them out — and the supply those cost
/// is supply they are paying for.
fn supply_used(game: Game, player: u8) -> u32 {
    // Counted internally at twice what the game shows, because a zergling costs half of one, so what
    // is used rounds up.
    let total: u32 = [
        bw_dat::Race::Zerg,
        bw_dat::Race::Terran,
        bw_dat::Race::Protoss,
    ]
    .into_iter()
    .map(|race| game.supply_used(player, race))
    .sum();
    total.wrapping_add(1) / 2
}

/// Whether a player has left the game, which the game marks by their slot's type, or been beaten,
/// which it marks by their victory state.
pub(super) unsafe fn is_out(game: Game, bw_players: *const bw::Player, player: u8) -> bool {
    unsafe {
        let left = matches!((*bw_players.add(player as usize)).player_type, 10 | 11);
        let beaten = matches!((**game).victory_state[player as usize], 1 | 2);
        left || beaten
    }
}

/// Where a player's game began, in map pixels.
fn start_position(game: Game, player: u8) -> (i16, i16) {
    let position = unsafe { (**game).start_position.get(player as usize).copied() };
    match position {
        Some([x, y]) => (x as i16, y as i16),
        None => (0, 0),
    }
}

#[cfg(test)]
mod tests {
    use bw_dat::unit;

    use super::*;

    /// A unit slot as the game leaves it: a living unit standing about, or anything else.
    fn slot(
        sprite: *mut bw::Sprite,
        player: u8,
        unit_id: UnitId,
        order: bw_dat::OrderId,
    ) -> bw::Unit {
        let mut slot: bw::Unit = unsafe { std::mem::zeroed() };
        slot.flingy.sprite = sprite;
        slot.player = player;
        slot.unit_id = unit_id.0;
        slot.order = order.0;
        slot.flags = 1;
        slot.build_queue = [unit::NONE.0; 5];
        slot
    }

    #[test]
    fn a_unit_leaves_the_roster_in_the_frame_it_is_killed() {
        let mut sprite: bw::Sprite = unsafe { std::mem::zeroed() };
        let sprite = &raw mut sprite;
        let mut killed = slot(sprite, 0, unit::MARINE, order::DIE);
        // Given the order to die this frame, which has not run yet.
        killed.order_state = 0;
        let mut hallucination = slot(sprite, 1, unit::ZEALOT, order::STOP);
        hallucination.flags |= 0x4000_0000;
        let mut slots = [
            slot(sprite, 0, unit::SCV, order::STOP),
            killed,
            hallucination,
            slot(std::ptr::null_mut(), 0, unit::SCV, order::STOP),
            slot(sprite, 11, unit::MINERAL_FIELD_1, order::STOP),
            slot(sprite, 1, unit::ZEALOT, order::STOP),
        ];
        let units = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
        let roster = read_roster(&units);
        assert_eq!(
            roster
                .iter()
                .map(|unit| (unit.unique_id, unit.unit_id))
                .collect::<Vec<_>>(),
            [(1, unit::SCV), (6, unit::ZEALOT)]
        );
    }
}
