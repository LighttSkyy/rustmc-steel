//! Furnace block entity, vanilla `AbstractFurnaceBlockEntity`.

use std::{
    mem,
    sync::{Arc, Weak},
};

use glam::DVec3;
use simdnbt::ToNbtTag;
use simdnbt::borrow::{BaseNbtCompound as BorrowedNbtCompound, NbtCompound as NbtCompoundView};
use simdnbt::owned::{NbtCompound, NbtList, NbtTag};
use steel_registry::blocks::block_state_ext::BlockStateExt as _;
use steel_registry::blocks::properties::BlockStateProperties;
use steel_registry::item_stack::ItemStack;
use steel_registry::recipe::SmeltingRecipe;
use steel_registry::{REGISTRY, vanilla_block_entity_types, vanilla_items};
use steel_utils::types::UpdateFlags;
use steel_utils::{
    BlockPos, BlockStateId, DowncastType, DowncastTypeKey, Identifier, locks::SyncMutex,
};

use crate::block_entity::{BlockEntity, BlockEntityBase};
use crate::entity::entities::ExperienceOrbEntity;
use crate::fuel_values::fuel_values;
use crate::inventory::container::Container;
use crate::inventory::lock::{ContainerRef, SharedContainer};
use crate::world::World;

/// The slot holding what is being smelted.
pub const SLOT_INPUT: usize = 0;
/// The slot holding the fuel.
pub const SLOT_FUEL: usize = 1;
/// The slot holding what came out.
pub const SLOT_RESULT: usize = 2;
/// Slots in a furnace.
pub const FURNACE_SLOTS: usize = 3;
/// Cook time used when an input has no recipe, vanilla `getTotalCookTime`.
const DEFAULT_COOKING_TIME: i32 = 200;
/// Ticks of progress lost per tick while the fire is out.
const BURN_COOL_SPEED: i32 = 2;

/// Furnace block entity: three slots plus the burn and cook timers.
pub struct FurnaceBlockEntity {
    base: Arc<BlockEntityBase>,
    container: Arc<SyncMutex<FurnaceContainer>>,
    container_ref: ContainerRef,
}

/// A furnace's contents and the timers the client sees as the fire and arrow.
///
/// The timers live with the items so the ticker, the menu and the container
/// callbacks all reach them under one lock.
pub struct FurnaceContainer {
    items: Vec<ItemStack>,
    /// Ticks of fuel left in the fire.
    lit_time_remaining: i32,
    /// Ticks the current fuel burns for in total, the height of the flame.
    lit_total_time: i32,
    /// Ticks the current item has been cooking.
    cooking_timer: i32,
    /// Ticks the current item needs, the length of the arrow.
    cooking_total_time: i32,
    /// How many times each recipe has been smelted since a player last took
    /// the result, which is what the experience is paid for.
    recipes_used: Vec<(Identifier, i32)>,
}

// SAFETY: This key is owned by Steel and uniquely identifies `FurnaceBlockEntity`.
unsafe impl DowncastType for FurnaceBlockEntity {
    const TYPE_KEY: DowncastTypeKey = DowncastTypeKey::new("steel:block_entity/furnace");
}

// SAFETY: This key is owned by Steel and uniquely identifies the independently
// lockable inventory data used by a furnace block entity.
unsafe impl DowncastType for FurnaceContainer {
    const TYPE_KEY: DowncastTypeKey = DowncastTypeKey::new("steel:container/furnace");
}

impl FurnaceBlockEntity {
    /// Creates a new furnace block entity.
    #[must_use]
    pub fn new(level: Weak<World>, pos: BlockPos, state: BlockStateId) -> Self {
        let base = Arc::new(BlockEntityBase::new(
            &vanilla_block_entity_types::FURNACE,
            level,
            pos,
            state,
        ));
        let container = Arc::new(SyncMutex::new(FurnaceContainer {
            items: vec![ItemStack::empty(); FURNACE_SLOTS],
            lit_time_remaining: 0,
            lit_total_time: 0,
            cooking_timer: 0,
            cooking_total_time: 0,
            recipes_used: Vec::new(),
        }));
        let shared_container: SharedContainer = container.clone();
        Self {
            container_ref: ContainerRef::owned_by_block_entity(shared_container, Arc::clone(&base)),
            base,
            container,
        }
    }

    /// Returns the shared container behind this furnace.
    #[must_use]
    pub fn container(&self) -> Arc<SyncMutex<FurnaceContainer>> {
        Arc::clone(&self.container)
    }
}

/// Drops the experience owed for `recipes_used` at `position`.
///
/// Mirrors vanilla `getRecipesToAwardAndPopExperience`, minus the recipe book
/// and the criterion trigger, which Steel has no foundation for.
pub fn award_smelting_experience(
    world: &Arc<World>,
    position: DVec3,
    recipes_used: Vec<(Identifier, i32)>,
) {
    for (recipe_id, count) in recipes_used {
        let Some(recipe) = REGISTRY
            .recipes
            .iter_smelting()
            .find(|recipe| recipe.id == recipe_id)
        else {
            continue;
        };
        ExperienceOrbEntity::award(world, position, experience_reward(count, recipe.experience));
    }
}

/// Vanilla `createExperience`: the fractional part is a chance at one more
/// point.
fn experience_reward(count: i32, experience: f32) -> i32 {
    let total = count as f32 * experience;
    let mut reward = total.floor() as i32;
    let fraction = total - total.floor();
    if fraction != 0.0 && rand::random::<f32>() < fraction {
        reward += 1;
    }
    reward
}

impl BlockEntity for FurnaceBlockEntity {
    fn base(&self) -> &BlockEntityBase {
        &self.base
    }

    /// Vanilla `AbstractFurnaceBlockEntity.serverTick`.
    fn tick(&self, world: &Arc<World>) {
        let pos = self.get_block_pos();
        let state = self.get_block_state();

        let (was_lit, is_lit, changed) = self.container.lock().tick();

        if was_lit != is_lit {
            let lit_state = state.set_value(&BlockStateProperties::LIT, is_lit);
            world.set_block(pos, lit_state, UpdateFlags::UPDATE_ALL);
        }

        if changed || was_lit != is_lit {
            self.set_changed();
        }
    }

    fn pre_remove_side_effects(&self, pos: BlockPos, _state: BlockStateId) {
        let items = {
            let mut container = self.container.lock();
            mem::replace(
                &mut container.items,
                vec![ItemStack::empty(); FURNACE_SLOTS],
            )
        };
        let Some(world) = self.get_level() else {
            return;
        };
        for item in items {
            world.drop_item_stack(pos, item);
        }
        // Vanilla pays out the stored experience where the furnace stood.
        let (x, y, z) = pos.get_center();
        let recipes_used = self.container.lock().take_recipes_used();
        award_smelting_experience(&world, DVec3::new(x, y, z), recipes_used);
    }

    fn load_additional(&self, nbt: &BorrowedNbtCompound<'_>) {
        let nbt_view: NbtCompoundView<'_, '_> = nbt.into();
        let mut container = self.container.lock();
        container.items.fill(ItemStack::empty());

        if let Some(items_list) = nbt_view.list("Items")
            && let Some(compounds) = items_list.compounds()
        {
            for compound in compounds {
                if let Some(slot) = compound.byte("Slot") {
                    let slot = slot as usize;
                    if slot < FURNACE_SLOTS
                        && let Some(item) = ItemStack::from_borrowed_compound(&compound)
                    {
                        container.items[slot] = item;
                    }
                }
            }
        }

        container.cooking_timer = i32::from(nbt_view.short("cooking_time_spent").unwrap_or(0));
        container.cooking_total_time = i32::from(nbt_view.short("cooking_total_time").unwrap_or(0));
        container.lit_time_remaining = i32::from(nbt_view.short("lit_time_remaining").unwrap_or(0));
        container.lit_total_time = i32::from(nbt_view.short("lit_total_time").unwrap_or(0));

        container.recipes_used.clear();
        if let Some(recipes_used) = nbt_view.compound("RecipesUsed") {
            for (key, value) in recipes_used.iter() {
                let Some(count) = value.int() else {
                    continue;
                };
                let Ok(id) = key.to_string().parse::<Identifier>() else {
                    continue;
                };
                container.recipes_used.push((id, count));
            }
        }
    }

    fn save_additional(&self, nbt: &mut NbtCompound) {
        let container = self.container.lock();

        let mut items: Vec<NbtCompound> = Vec::new();
        for (slot, item) in container.items.iter().enumerate() {
            if !item.is_empty()
                && let NbtTag::Compound(mut item_nbt) = item.clone().to_nbt_tag()
            {
                item_nbt.insert("Slot", slot as i8);
                items.push(item_nbt);
            }
        }
        nbt.insert("Items", NbtList::Compound(items));

        nbt.insert("cooking_time_spent", container.cooking_timer as i16);
        nbt.insert("cooking_total_time", container.cooking_total_time as i16);
        nbt.insert("lit_time_remaining", container.lit_time_remaining as i16);
        nbt.insert("lit_total_time", container.lit_total_time as i16);

        let mut recipes_used = NbtCompound::new();
        for (recipe_id, count) in &container.recipes_used {
            recipes_used.insert(recipe_id.to_string(), *count);
        }
        nbt.insert("RecipesUsed", NbtTag::Compound(recipes_used));
    }

    fn container_ref(&self) -> Option<ContainerRef> {
        Some(self.container_ref.clone())
    }
}

impl FurnaceContainer {
    /// Ticks of fuel left in the fire.
    #[must_use]
    pub const fn lit_time_remaining(&self) -> i32 {
        self.lit_time_remaining
    }

    /// Ticks the current fuel burns for in total.
    #[must_use]
    pub const fn lit_total_time(&self) -> i32 {
        self.lit_total_time
    }

    /// Ticks the current item has been cooking.
    #[must_use]
    pub const fn cooking_timer(&self) -> i32 {
        self.cooking_timer
    }

    /// Ticks the current item needs in total.
    #[must_use]
    pub const fn cooking_total_time(&self) -> i32 {
        self.cooking_total_time
    }

    /// Takes the recipes smelted since the last payout.
    #[must_use]
    pub fn take_recipes_used(&mut self) -> Vec<(Identifier, i32)> {
        mem::take(&mut self.recipes_used)
    }

    /// Runs one tick of vanilla's furnace loop.
    ///
    /// Returns whether the fire was lit before this tick, whether it is lit
    /// after it, and whether anything worth saving changed.
    fn tick(&mut self) -> (bool, bool, bool) {
        let mut changed = false;
        let was_lit = self.lit_time_remaining > 0;
        let mut is_lit = if was_lit {
            self.lit_time_remaining -= 1;
            self.lit_time_remaining > 0
        } else {
            false
        };

        let has_fuel = !self.items[SLOT_FUEL].is_empty();
        let has_ingredient = !self.items[SLOT_INPUT].is_empty();

        if is_lit || (has_fuel && has_ingredient) {
            if has_ingredient {
                self.tick_cooking(&mut is_lit, &mut changed);
            } else {
                self.cooking_timer = 0;
            }
        } else if self.cooking_timer > 0 {
            self.cooking_timer =
                (self.cooking_timer - BURN_COOL_SPEED).clamp(0, self.cooking_total_time);
        }

        (was_lit, is_lit, changed)
    }

    /// The part of the loop that runs while there is something to smelt.
    fn tick_cooking(&mut self, is_lit: &mut bool, changed: &mut bool) {
        let Some(recipe) = REGISTRY
            .recipes
            .find_smelting_recipe(&self.items[SLOT_INPUT])
        else {
            return;
        };
        let burn_result = recipe.assemble_result(self.items[SLOT_INPUT].count(), false);

        if burn_result.is_empty() || !self.can_burn(&burn_result) {
            self.cooking_timer = 0;
            return;
        }

        if !*is_lit {
            let lit_time = fuel_values().burn_duration(&self.items[SLOT_FUEL]);
            self.lit_time_remaining = lit_time;
            self.lit_total_time = lit_time;
            if lit_time > 0 {
                self.consume_fuel();
                *is_lit = true;
                *changed = true;
            }
        }

        if !*is_lit {
            self.cooking_timer = 0;
            return;
        }

        self.cooking_timer += 1;
        if self.cooking_timer == self.cooking_total_time {
            self.cooking_timer = 0;
            self.cooking_total_time = recipe.cooking_time;
            self.burn(&burn_result);
            self.record_recipe_used(recipe);
            *changed = true;
        }
    }

    /// Vanilla `canBurn`: the result slot must have room for the output.
    fn can_burn(&self, burn_result: &ItemStack) -> bool {
        let result = &self.items[SLOT_RESULT];
        if result.is_empty() {
            return true;
        }
        if !ItemStack::is_same_item_same_components(result, burn_result) {
            return false;
        }

        let total = result.count() + burn_result.count();
        total <= self.get_max_stack_size().min(burn_result.max_stack_size())
    }

    /// Vanilla `consumeFuel`: an emptied fuel item leaves its remainder behind.
    fn consume_fuel(&mut self) {
        let remainder = self.items[SLOT_FUEL].item().get_crafting_remainder();
        self.items[SLOT_FUEL].shrink(1);
        if self.items[SLOT_FUEL].is_empty() {
            self.items[SLOT_FUEL] = remainder;
        }
    }

    /// Vanilla `burn`: moves one finished item into the result slot.
    fn burn(&mut self, burn_result: &ItemStack) {
        if self.items[SLOT_RESULT].is_empty() {
            self.items[SLOT_RESULT] = burn_result.clone();
        } else {
            self.items[SLOT_RESULT].grow(burn_result.count());
        }

        // Smelting a wet sponge fills the bucket beside it.
        if self.items[SLOT_INPUT].is(&vanilla_items::WET_SPONGE)
            && self.items[SLOT_FUEL].is(&vanilla_items::BUCKET)
        {
            self.items[SLOT_FUEL] = ItemStack::new(&vanilla_items::WATER_BUCKET);
        }

        self.items[SLOT_INPUT].shrink(1);
    }

    /// Vanilla `setRecipeUsed`: counts one more smelt of this recipe.
    fn record_recipe_used(&mut self, recipe: &'static SmeltingRecipe) {
        if let Some(used) = self
            .recipes_used
            .iter_mut()
            .find(|(id, _)| *id == recipe.id)
        {
            used.1 += 1;
            return;
        }
        self.recipes_used.push((recipe.id.clone(), 1));
    }

    /// Vanilla `getTotalCookTime`.
    fn total_cook_time(&self) -> i32 {
        REGISTRY
            .recipes
            .find_smelting_recipe(&self.items[SLOT_INPUT])
            .map_or(DEFAULT_COOKING_TIME, |recipe| recipe.cooking_time)
    }
}

impl Container for FurnaceContainer {
    fn items(&self) -> &[ItemStack] {
        &self.items
    }

    fn items_mut(&mut self) -> &mut [ItemStack] {
        &mut self.items
    }

    fn get_container_size(&self) -> usize {
        FURNACE_SLOTS
    }

    /// Vanilla `AbstractFurnaceBlockEntity.setItem`: a new input restarts the
    /// progress arrow.
    fn set_item(&mut self, slot: usize, mut stack: ItemStack) {
        if slot >= FURNACE_SLOTS {
            return;
        }

        let same_as_before =
            !stack.is_empty() && ItemStack::is_same_item_same_components(&self.items[slot], &stack);
        let max_stack_size = self.get_max_stack_size_for_item(&stack);
        if !stack.is_empty() && stack.count() > max_stack_size {
            stack.set_count(max_stack_size);
        }
        self.items[slot] = stack;

        if slot == SLOT_INPUT && !same_as_before {
            self.cooking_total_time = self.total_cook_time();
            self.cooking_timer = 0;
        }
    }

    /// Vanilla `canPlaceItem`: nothing goes into the result slot, and only fuel
    /// or a bucket goes into the fuel slot.
    fn can_place_item(&self, slot: usize, stack: &ItemStack) -> bool {
        match slot {
            SLOT_RESULT => false,
            SLOT_FUEL => {
                fuel_values().is_fuel(stack)
                    || (stack.is(&vanilla_items::BUCKET)
                        && !self.items[SLOT_FUEL].is(&vanilla_items::BUCKET))
            }
            _ => true,
        }
    }

    fn get_max_stack_size(&self) -> i32 {
        64
    }

    fn set_changed(&mut self) {}
}

#[cfg(test)]
mod tests;
