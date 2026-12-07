//! What a unit is worth: the units.dat facts the stats read, and what a player spent to have one,
//! or to have researched what they have.

use bw_dat::{TechId, UnitId, UpgradeId, unit};

/// The units.dat facts the stats are worked out from, behind a trait so they can be worked out from
/// a table made up for a test rather than from the game's own.
pub trait UnitCatalog {
    /// units.dat's flags word for `id`.
    fn flags(&self, id: UnitId) -> u32;
    /// What units.dat says one order of `id` costs, which for a kind that hatches in pairs is the
    /// price of the pair.
    fn mineral_cost(&self, id: UnitId) -> u32;
    fn gas_cost(&self, id: UnitId) -> u32;
    /// The supply one `id` takes, in the halves the game counts in: one for a zergling.
    fn supply_cost(&self, id: UnitId) -> u32;

    fn is_building(&self, id: UnitId) -> bool {
        self.flags(id) & 0x1 != 0
    }

    fn is_worker(&self, id: UnitId) -> bool {
        self.flags(id) & 0x8 != 0
    }

    fn is_subunit(&self, id: UnitId) -> bool {
        self.flags(id) & 0x10 != 0
    }

    /// Whether one egg of this kind hatches two units, so units.dat's cost is for both of them.
    fn hatches_in_pairs(&self, id: UnitId) -> bool {
        self.flags(id) & 0x400 != 0
    }

    fn is_powerup(&self, id: UnitId) -> bool {
        self.flags(id) & 0x800 != 0
    }

    fn is_town_hall(&self, id: UnitId) -> bool {
        self.flags(id) & 0x1000 != 0
    }
}

/// The game's own units.dat.
pub struct DatUnits;

impl UnitCatalog for DatUnits {
    fn flags(&self, id: UnitId) -> u32 {
        id.flags()
    }

    fn mineral_cost(&self, id: UnitId) -> u32 {
        id.mineral_cost()
    }

    fn gas_cost(&self, id: UnitId) -> u32 {
        id.gas_cost()
    }

    fn supply_cost(&self, id: UnitId) -> u32 {
        id.supply_cost()
    }
}

/// What research costs, behind a trait for the same reason as [`UnitCatalog`].
pub trait ResearchCatalog {
    /// What researching `level` (counted from 1) of an upgrade costs: the upgrade's price, and its
    /// factor once for every level past the first.
    fn upgrade_cost(&self, id: UpgradeId, level: u8) -> HalfCost;
    /// What researching a technology costs.
    fn tech_cost(&self, id: TechId) -> HalfCost;
}

impl ResearchCatalog for DatUnits {
    fn upgrade_cost(&self, id: UpgradeId, level: u8) -> HalfCost {
        let past_first = u32::from(level.saturating_sub(1));
        HalfCost::whole_of(
            id.mineral_cost()
                .saturating_add(id.mineral_factor().saturating_mul(past_first)),
            id.gas_cost()
                .saturating_add(id.gas_factor().saturating_mul(past_first)),
        )
    }

    fn tech_cost(&self, id: TechId) -> HalfCost {
        HalfCost::whole_of(id.mineral_cost(), id.gas_cost())
    }
}

/// Minerals and gas, counted in halves so that one of a pair is exact.
#[derive(Copy, Clone, Default, PartialEq, Eq, Debug)]
pub struct HalfCost {
    pub minerals: u32,
    pub gas: u32,
}

impl HalfCost {
    /// Whole minerals and gas, counted in halves.
    pub fn whole_of(minerals: u32, gas: u32) -> HalfCost {
        HalfCost {
            minerals: minerals.saturating_mul(2),
            gas: gas.saturating_mul(2),
        }
    }

    pub fn add(self, other: HalfCost) -> HalfCost {
        HalfCost {
            minerals: self.minerals.saturating_add(other.minerals),
            gas: self.gas.saturating_add(other.gas),
        }
    }

    pub fn times(self, count: u32) -> HalfCost {
        HalfCost {
            minerals: self.minerals.saturating_mul(count),
            gas: self.gas.saturating_mul(count),
        }
    }

    /// Both resources together, still in halves.
    pub fn total(self) -> u32 {
        self.minerals.saturating_add(self.gas)
    }

    /// Whole minerals and gas, rounded down.
    pub fn whole(self) -> (u32, u32) {
        (self.minerals / 2, self.gas / 2)
    }
}

/// The units a kind is made out of, which units.dat cannot say: it prices a morph or a merge as the
/// step alone, so a lurker costs what turning a hydralisk into one costs and an archon costs
/// nothing.
fn consumed_units(id: UnitId) -> &'static [(UnitId, u32)] {
    match id {
        unit::LURKER => &[(unit::HYDRALISK, 1)],
        unit::GUARDIAN | unit::DEVOURER => &[(unit::MUTALISK, 1)],
        unit::ARCHON => &[(unit::HIGH_TEMPLAR, 2)],
        unit::DARK_ARCHON => &[(unit::DARK_TEMPLAR, 2)],
        _ => &[],
    }
}

/// What a player spent to have one unit of `id`, in halves: its own price, halved for a kind that
/// hatches in pairs, plus everything spent on the units it was made out of.
///
/// A lurker egg and a cocoon are valued as the hydralisk and the mutalisk inside them. Valued as
/// eggs, an army would drop by every unit that starts a morph and jump back when it finishes; the
/// price of the morph itself is only counted once the morph is.
///
/// An archon is valued as its two templar from the frame they merge, which is also the frame the
/// game counts it completed: the templar that becomes the archon is completed as one at once, and
/// its partner leaves the counts on its own next order step, without being counted a loss.
pub fn invested_cost(catalog: &impl UnitCatalog, id: UnitId) -> HalfCost {
    match id {
        unit::LURKER_EGG => return invested_cost(catalog, unit::HYDRALISK),
        unit::COCOON => return invested_cost(catalog, unit::MUTALISK),
        _ => {}
    }
    let share = match catalog.hatches_in_pairs(id) {
        true => 1,
        false => 2,
    };
    let own = HalfCost {
        minerals: catalog.mineral_cost(id).saturating_mul(share),
        gas: catalog.gas_cost(id).saturating_mul(share),
    };
    consumed_units(id)
        .iter()
        .fold(own, |total, &(source, count)| {
            total.add(invested_cost(catalog, source).times(count))
        })
}

/// What a player paid for one unit of `id` they own, all told, for the score their chance of
/// winning is read from: what [`invested_cost`] says an army unit cost, and every other unit and
/// building at its price, which for a zerg building includes the drone it was made of and the
/// building it morphed from. The game's placeholders, which units.dat prices at a mineral and a gas
/// or less (larvae, eggs, spider mines, broodlings, the turret half of a unit), are worth nothing:
/// nobody paid for one, and an egg is worth what hatches from it (see [`morph_cost`]).
pub fn owned_cost(catalog: &impl UnitCatalog, id: UnitId) -> HalfCost {
    let price = HalfCost::whole_of(catalog.mineral_cost(id), catalog.gas_cost(id));
    if let Some(from) = building_morphed_from(id) {
        return price.add(owned_cost(catalog, from));
    }
    if made_from_drone(id) {
        return price.add(owned_cost(catalog, unit::DRONE));
    }
    let made_of_others =
        matches!(id, unit::LURKER_EGG | unit::COCOON) || !consumed_units(id).is_empty();
    if !made_of_others && catalog.mineral_cost(id) <= 1 && catalog.gas_cost(id) <= 1 {
        return HalfCost::default();
    }
    invested_cost(catalog, id)
}

/// What a unit partway through turning from `from` into `into` adds to what its owner owns, which
/// the game still counts as `from`: an egg everything that hatches from it, and anything else what
/// the step to `into` cost, since [`owned_cost`] already counts `from` itself.
pub fn morph_cost(catalog: &impl UnitCatalog, from: UnitId, into: UnitId) -> HalfCost {
    let becoming = owned_cost(catalog, into);
    if from == unit::EGG {
        // An egg of a kind that hatches in pairs holds the pair.
        return match catalog.hatches_in_pairs(into) {
            true => becoming.times(2),
            false => becoming,
        };
    }
    let was = owned_cost(catalog, from);
    HalfCost {
        minerals: becoming.minerals.saturating_sub(was.minerals),
        gas: becoming.gas.saturating_sub(was.gas),
    }
}

/// The building a zerg building morphed from, which units.dat prices the morph as the step from.
fn building_morphed_from(id: UnitId) -> Option<UnitId> {
    match id {
        unit::LAIR => Some(unit::HATCHERY),
        unit::HIVE => Some(unit::LAIR),
        unit::GREATER_SPIRE => Some(unit::SPIRE),
        unit::SUNKEN_COLONY | unit::SPORE_COLONY => Some(unit::CREEP_COLONY),
        _ => None,
    }
}

/// Whether a building is one a drone turns itself into, which units.dat prices without the drone.
fn made_from_drone(id: UnitId) -> bool {
    matches!(
        id,
        unit::HATCHERY
            | unit::NYDUS_CANAL
            | unit::HYDRALISK_DEN
            | unit::DEFILER_MOUND
            | unit::QUEENS_NEST
            | unit::EVOLUTION_CHAMBER
            | unit::ULTRALISK_CAVERN
            | unit::SPIRE
            | unit::SPAWNING_POOL
            | unit::CREEP_COLONY
            | unit::EXTRACTOR
    )
}

/// Whether units of a kind are counted from the moment they exist rather than once the game
/// completes them.
///
/// The shapes an army unit passes through on the way to a morph's end: the game never completes a
/// lurker egg or a cocoon, and completes the lurker, guardian or devourer that comes out of one only
/// once it has stepped out of it, while the hydralisk or mutalisk it started as left the completed
/// counts as the morph began. Counted by completion alone, an army would drop by every unit morphing
/// for as long as the morph takes. Everything a unit of these kinds is made of is already paid for,
/// so there is nothing about one still to wait for.
pub fn counted_from_creation(id: UnitId) -> bool {
    matches!(
        id,
        unit::LURKER_EGG | unit::COCOON | unit::LURKER | unit::GUARDIAN | unit::DEVOURER
    )
}

/// Whether a unit is part of what a player would fight with.
///
/// Buildings are what an army is made in rather than part of it, workers have a panel of their own,
/// subunits are the turret half of a unit already counted, and larvae, eggs and scarabs do not
/// survive being counted: an egg is a unit on the way, which the production panel is already
/// showing. Lurker eggs and cocoons are the exception, as units already in the army changing shape
/// (see [`invested_cost`]). Overlords are a zerg's supply, as depots and pylons are the other
/// races', whatever else they can be put to.
pub fn counts_as_army(catalog: &impl UnitCatalog, id: UnitId) -> bool {
    if catalog.is_building(id)
        || catalog.is_worker(id)
        || catalog.is_subunit(id)
        || catalog.is_powerup(id)
    {
        return false;
    }
    !matches!(id, unit::LARVA | unit::EGG | unit::SCARAB | unit::OVERLORD)
}

#[cfg(test)]
pub mod tests {
    use std::collections::HashMap;

    use super::*;

    /// A units.dat made of only the entries a test names: `(flags, minerals, gas)` per kind, and
    /// nothing for everything else.
    #[derive(Default)]
    /// Each kind's flags, mineral cost, gas cost and supply cost in halves.
    pub struct FakeUnits(pub HashMap<UnitId, (u32, u32, u32, u32)>);

    impl FakeUnits {
        /// The game's own prices and supply for the kinds the tests here use.
        pub fn standard() -> FakeUnits {
            let pair = 0x400;
            let building = 0x1;
            let worker = 0x8;
            let town_hall = 0x1000 | building;
            FakeUnits(HashMap::from([
                (unit::MARINE, (0, 50, 0, 2)),
                (unit::SCV, (worker, 50, 0, 2)),
                (unit::DRONE, (worker, 50, 0, 2)),
                (unit::ZERGLING, (pair, 50, 0, 1)),
                (unit::SCOURGE, (pair, 25, 75, 1)),
                (unit::HYDRALISK, (0, 75, 25, 2)),
                (unit::LURKER, (0, 50, 100, 4)),
                (unit::MUTALISK, (0, 100, 100, 4)),
                (unit::OVERLORD, (0, 100, 0, 0)),
                (unit::GUARDIAN, (0, 50, 100, 4)),
                (unit::DEVOURER, (0, 150, 50, 4)),
                (unit::HIGH_TEMPLAR, (0, 50, 150, 4)),
                (unit::DARK_TEMPLAR, (0, 125, 100, 4)),
                (unit::ARCHON, (0, 0, 0, 8)),
                (unit::DARK_ARCHON, (0, 0, 0, 8)),
                (unit::COMMAND_CENTER, (town_hall, 400, 0, 0)),
                (unit::HATCHERY, (town_hall, 300, 0, 0)),
                (unit::LAIR, (town_hall, 150, 100, 0)),
                (unit::HIVE, (town_hall, 200, 150, 0)),
                (unit::BARRACKS, (building, 150, 0, 0)),
                (unit::SPIRE, (building, 200, 150, 0)),
                (unit::GREATER_SPIRE, (building, 100, 150, 0)),
                (unit::SPAWNING_POOL, (building, 200, 0, 0)),
                (unit::NYDUS_CANAL, (building, 150, 0, 0)),
                (unit::CREEP_COLONY, (building, 75, 0, 0)),
                (unit::SUNKEN_COLONY, (building, 50, 0, 0)),
                (unit::EGG, (0, 1, 1, 0)),
                (unit::LARVA, (0, 1, 1, 0)),
            ]))
        }
    }

    /// A made-up price list for research: every upgrade 100 of each resource and 50 more a level
    /// past the first, and every technology 100 of each.
    impl ResearchCatalog for FakeUnits {
        fn upgrade_cost(&self, _id: UpgradeId, level: u8) -> HalfCost {
            let price = 100 + 50 * u32::from(level.saturating_sub(1));
            HalfCost::whole_of(price, price)
        }

        fn tech_cost(&self, _id: TechId) -> HalfCost {
            HalfCost::whole_of(100, 100)
        }
    }

    impl UnitCatalog for FakeUnits {
        fn flags(&self, id: UnitId) -> u32 {
            self.0.get(&id).map_or(0, |entry| entry.0)
        }

        fn mineral_cost(&self, id: UnitId) -> u32 {
            self.0.get(&id).map_or(0, |entry| entry.1)
        }

        fn gas_cost(&self, id: UnitId) -> u32 {
            self.0.get(&id).map_or(0, |entry| entry.2)
        }

        fn supply_cost(&self, id: UnitId) -> u32 {
            self.0.get(&id).map_or(0, |entry| entry.3)
        }
    }

    fn whole(id: UnitId) -> (u32, u32) {
        invested_cost(&FakeUnits::standard(), id).whole()
    }

    #[test]
    fn a_kind_that_hatches_in_pairs_costs_half_its_price_each() {
        let units = FakeUnits::standard();
        assert_eq!(
            invested_cost(&units, unit::ZERGLING).times(2).whole(),
            (50, 0)
        );
        assert_eq!(
            invested_cost(&units, unit::SCOURGE),
            HalfCost {
                minerals: 25,
                gas: 75,
            }
        );
        let mut flagged = FakeUnits::standard();
        flagged.0.insert(unit::MARINE, (0x400, 50, 0, 2));
        assert_eq!(invested_cost(&flagged, unit::MARINE).whole(), (25, 0));
    }

    #[test]
    fn a_morph_costs_what_it_was_made_from_too() {
        assert_eq!(whole(unit::LURKER), (125, 125));
        assert_eq!(whole(unit::GUARDIAN), (150, 200));
        assert_eq!(whole(unit::DEVOURER), (250, 150));
        assert_eq!(whole(unit::ARCHON), (100, 300));
        assert_eq!(whole(unit::DARK_ARCHON), (250, 200));
    }

    #[test]
    fn a_unit_made_once_costs_its_price() {
        assert_eq!(whole(unit::MARINE), (50, 0));
    }

    #[test]
    fn a_morph_in_progress_is_worth_what_went_into_it() {
        assert_eq!(whole(unit::LURKER_EGG), whole(unit::HYDRALISK));
        assert_eq!(whole(unit::COCOON), whole(unit::MUTALISK));
        let units = FakeUnits::standard();
        assert!(counts_as_army(&units, unit::LURKER_EGG));
        assert!(counts_as_army(&units, unit::COCOON));
        assert!(!counts_as_army(&units, unit::EGG));
    }

    fn owned(id: UnitId) -> (u32, u32) {
        owned_cost(&FakeUnits::standard(), id).whole()
    }

    #[test]
    fn a_zerg_building_owns_the_drone_and_the_building_it_came_from() {
        assert_eq!(owned(unit::SPAWNING_POOL), (250, 0));
        assert_eq!(owned(unit::HATCHERY), (350, 0));
        assert_eq!(owned(unit::LAIR), (500, 100));
        assert_eq!(owned(unit::HIVE), (700, 250));
        assert_eq!(owned(unit::SUNKEN_COLONY), (175, 0));
        assert_eq!(owned(unit::GREATER_SPIRE), (350, 300));
    }

    #[test]
    fn everything_else_owned_is_worth_its_price_and_placeholders_nothing() {
        assert_eq!(owned(unit::BARRACKS), (150, 0));
        assert_eq!(owned(unit::COMMAND_CENTER), (400, 0));
        assert_eq!(owned(unit::SCV), (50, 0));
        assert_eq!(owned(unit::ARCHON), (100, 300));
        assert_eq!(owned(unit::LURKER_EGG), owned(unit::HYDRALISK));
        assert_eq!(owned(unit::EGG), (0, 0));
        assert_eq!(owned(unit::LARVA), (0, 0));
    }

    #[test]
    fn a_morph_underway_adds_what_it_is_becoming() {
        let units = FakeUnits::standard();
        let adds = |from, into| morph_cost(&units, from, into).whole();
        assert_eq!(adds(unit::EGG, unit::ZERGLING), (50, 0));
        assert_eq!(adds(unit::EGG, unit::MUTALISK), (100, 100));
        assert_eq!(adds(unit::LURKER_EGG, unit::LURKER), (50, 100));
        assert_eq!(adds(unit::COCOON, unit::GUARDIAN), (50, 100));
        assert_eq!(adds(unit::HATCHERY, unit::LAIR), (150, 100));
        assert_eq!(adds(unit::CREEP_COLONY, unit::SUNKEN_COLONY), (50, 0));
    }
}
