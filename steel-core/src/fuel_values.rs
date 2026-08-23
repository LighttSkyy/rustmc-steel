//! How long each item burns in a furnace, vanilla `FuelValues`.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;
use steel_registry::item_stack::ItemStack;
use steel_registry::items::ItemRef;
use steel_registry::vanilla_item_tags::ItemTag;
use steel_registry::{REGISTRY, TaggedRegistryExt as _, vanilla_items};
use steel_utils::Identifier;

/// Vanilla's base unit: one coal smelts eight items, one item per this many
/// ticks.
const BASE_UNIT: i32 = 200;

/// The burn time of every fuel item.
pub struct FuelValues {
    values: FxHashMap<Identifier, i32>,
}

impl FuelValues {
    /// Returns whether this item can fuel a furnace.
    #[must_use]
    pub fn is_fuel(&self, stack: &ItemStack) -> bool {
        self.values.contains_key(&stack.item().key)
    }

    /// Returns how many ticks this item burns for, or zero if it is not fuel.
    #[must_use]
    pub fn burn_duration(&self, stack: &ItemStack) -> i32 {
        if stack.is_empty() {
            return 0;
        }
        self.values
            .get(&stack.item().key)
            .copied()
            .unwrap_or_default()
    }

    /// Adds one item, replacing whatever a tag gave it before, like vanilla's
    /// `Builder.putInternal`.
    fn add(&mut self, item: ItemRef, burn_ticks: i32) -> &mut Self {
        self.values.insert(item.key.clone(), burn_ticks);
        self
    }

    /// Adds every item of a tag.
    fn add_tag(&mut self, tag: &Identifier, burn_ticks: i32) -> &mut Self {
        for item in REGISTRY.items.iter_tag(tag) {
            self.values.insert(item.key.clone(), burn_ticks);
        }
        self
    }

    /// Drops every item of a tag back out again.
    fn remove_tag(&mut self, tag: &Identifier) -> &mut Self {
        for item in REGISTRY.items.iter_tag(tag) {
            self.values.remove(&item.key);
        }
        self
    }
}

/// Returns the server's fuel table, building it on first use.
///
/// Vanilla rebuilds this per server from the item registry; Steel's registry is
/// frozen before any furnace can tick, so one shared table is enough.
pub fn fuel_values() -> &'static FuelValues {
    static FUEL_VALUES: OnceLock<FuelValues> = OnceLock::new();
    FUEL_VALUES.get_or_init(vanilla_burn_times)
}

/// Mirrors vanilla `FuelValues.vanillaBurnTimes`, in the same order: a later
/// entry wins over an earlier one, and the last step drops nether wood again.
fn vanilla_burn_times() -> FuelValues {
    let mut fuel = FuelValues {
        values: FxHashMap::default(),
    };

    fuel.add(&vanilla_items::LAVA_BUCKET, BASE_UNIT * 100)
        .add(&vanilla_items::COAL_BLOCK, BASE_UNIT * 8 * 10)
        .add(&vanilla_items::BLAZE_ROD, BASE_UNIT * 12)
        .add(&vanilla_items::COAL, BASE_UNIT * 8)
        .add(&vanilla_items::CHARCOAL, BASE_UNIT * 8)
        .add_tag(&ItemTag::LOGS, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::BAMBOO_BLOCKS, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::PLANKS, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::BAMBOO_MOSAIC, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::WOODEN_STAIRS, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::BAMBOO_MOSAIC_STAIRS, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::WOODEN_SLABS, BASE_UNIT * 3 / 4)
        .add(&vanilla_items::BAMBOO_MOSAIC_SLAB, BASE_UNIT * 3 / 4)
        .add_tag(&ItemTag::WOODEN_TRAPDOORS, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::WOODEN_PRESSURE_PLATES, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::WOODEN_SHELVES, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::WOODEN_FENCES, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::FENCE_GATES, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::NOTE_BLOCK, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::BOOKSHELF, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::CHISELED_BOOKSHELF, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::LECTERN, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::JUKEBOX, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::CHEST, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::TRAPPED_CHEST, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::CRAFTING_TABLE, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::DAYLIGHT_DETECTOR, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::BANNERS, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::BOW, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::FISHING_ROD, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::LADDER, BASE_UNIT * 3 / 2)
        .add_tag(&ItemTag::SIGNS, BASE_UNIT)
        .add_tag(&ItemTag::HANGING_SIGNS, BASE_UNIT * 4)
        .add(&vanilla_items::WOODEN_SHOVEL, BASE_UNIT)
        .add(&vanilla_items::WOODEN_SWORD, BASE_UNIT)
        .add(&vanilla_items::WOODEN_SPEAR, BASE_UNIT)
        .add(&vanilla_items::WOODEN_HOE, BASE_UNIT)
        .add(&vanilla_items::WOODEN_AXE, BASE_UNIT)
        .add(&vanilla_items::WOODEN_PICKAXE, BASE_UNIT)
        .add_tag(&ItemTag::WOODEN_DOORS, BASE_UNIT)
        .add_tag(&ItemTag::BOATS, BASE_UNIT * 6)
        .add_tag(&ItemTag::WOOL, BASE_UNIT / 2)
        .add_tag(&ItemTag::WOODEN_BUTTONS, BASE_UNIT / 2)
        .add(&vanilla_items::STICK, BASE_UNIT / 2)
        .add_tag(&ItemTag::SAPLINGS, BASE_UNIT / 2)
        .add(&vanilla_items::BOWL, BASE_UNIT / 2)
        .add_tag(&ItemTag::WOOL_CARPETS, 1 + BASE_UNIT / 3)
        .add(&vanilla_items::DRIED_KELP_BLOCK, 1 + BASE_UNIT * 20)
        .add(&vanilla_items::CROSSBOW, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::BAMBOO, BASE_UNIT / 4)
        .add(&vanilla_items::DEAD_BUSH, BASE_UNIT / 2)
        .add(&vanilla_items::SHORT_DRY_GRASS, BASE_UNIT / 2)
        .add(&vanilla_items::TALL_DRY_GRASS, BASE_UNIT / 2)
        .add(&vanilla_items::SCAFFOLDING, BASE_UNIT / 4)
        .add(&vanilla_items::LOOM, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::BARREL, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::CARTOGRAPHY_TABLE, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::FLETCHING_TABLE, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::SMITHING_TABLE, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::COMPOSTER, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::AZALEA, BASE_UNIT / 2)
        .add(&vanilla_items::FLOWERING_AZALEA, BASE_UNIT / 2)
        .add(&vanilla_items::MANGROVE_ROOTS, BASE_UNIT * 3 / 2)
        .add(&vanilla_items::LEAF_LITTER, BASE_UNIT / 2)
        .remove_tag(&ItemTag::NON_FLAMMABLE_WOOD);

    fuel
}

#[cfg(test)]
mod tests {
    use steel_registry::init_vanilla_registry;

    use super::*;

    fn stack(item: ItemRef) -> ItemStack {
        ItemStack::new(item)
    }

    #[test]
    fn coal_smelts_eight_items() {
        init_vanilla_registry();
        let fuel = fuel_values();

        assert_eq!(fuel.burn_duration(&stack(&vanilla_items::COAL)), 1600);
        assert_eq!(fuel.burn_duration(&stack(&vanilla_items::CHARCOAL)), 1600);
        assert_eq!(
            fuel.burn_duration(&stack(&vanilla_items::LAVA_BUCKET)),
            20000
        );
    }

    #[test]
    fn planks_and_slabs_keep_their_own_times() {
        init_vanilla_registry();
        let fuel = fuel_values();

        // A slab is half a plank, and vanilla adds the slab tag after the plank
        // tag so the shorter time wins.
        assert_eq!(fuel.burn_duration(&stack(&vanilla_items::OAK_PLANKS)), 300);
        assert_eq!(fuel.burn_duration(&stack(&vanilla_items::OAK_SLAB)), 150);
        assert_eq!(fuel.burn_duration(&stack(&vanilla_items::OAK_LOG)), 300);
    }

    #[test]
    fn nether_wood_does_not_burn() {
        init_vanilla_registry();
        let fuel = fuel_values();

        // Crimson and warped wood match the wooden tags but vanilla removes
        // them again at the end of the table.
        assert!(!fuel.is_fuel(&stack(&vanilla_items::CRIMSON_PLANKS)));
        assert!(!fuel.is_fuel(&stack(&vanilla_items::WARPED_STAIRS)));
        assert!(!fuel.is_fuel(&stack(&vanilla_items::CRIMSON_DOOR)));
    }

    #[test]
    fn ordinary_items_are_not_fuel() {
        init_vanilla_registry();
        let fuel = fuel_values();

        assert!(!fuel.is_fuel(&stack(&vanilla_items::STONE)));
        assert!(!fuel.is_fuel(&stack(&vanilla_items::IRON_INGOT)));
        assert_eq!(fuel.burn_duration(&ItemStack::empty()), 0);
    }
}
