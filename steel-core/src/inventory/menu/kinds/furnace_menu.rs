//! Furnace menu, vanilla `AbstractFurnaceMenu`.

use std::sync::Arc;

use glam::DVec3;
use steel_registry::blocks::block_state_ext::BlockStateExt as _;
use steel_registry::{REGISTRY, vanilla_blocks, vanilla_items, vanilla_menu_types};
use steel_utils::{BlockPos, DowncastType, DowncastTypeKey, locks::Shared};

use crate::block_entity::entities::{
    FURNACE_SLOTS, FurnaceContainer, SLOT_FUEL, SLOT_INPUT, SLOT_RESULT, award_smelting_experience,
};
use crate::fuel_values::fuel_values;
use crate::inventory::{
    lock::ContainerRef,
    prelude::*,
    slots::{NormalSlot, SlotStorage},
};
use crate::player::player_inventory::PlayerInventory;
use crate::world::World;

/// Data slots a furnace publishes, vanilla `AbstractFurnaceMenu.DATA_COUNT`.
const DATA_COUNT: usize = 4;

/// Builds the furnace menu over a live furnace's container.
#[must_use]
pub fn furnace(
    inventory: Shared<PlayerInventory>,
    container_id: u8,
    furnace_container: ContainerRef,
    pos: BlockPos,
    world: &Arc<World>,
) -> Menu {
    let mut builder = MenuBuilder::new(&vanilla_menu_types::FURNACE, container_id);

    let mut container_slots = builder.split(furnace_container.clone());
    let input = builder.section_with(&mut container_slots, 1, SectionKind::Normal);
    let fuel = builder.section_with(
        &mut container_slots,
        1,
        SectionKind::custom(|container, index| {
            Box::new(FurnaceFuelSlot::new(container.clone(), index))
        }),
    );
    let result = builder.section_with(&mut container_slots, 1, {
        let world = Arc::clone(world);
        SectionKind::custom(move |container, index| {
            Box::new(FurnaceResultSlot::new(
                container.clone(),
                index,
                Arc::clone(&world),
                pos,
            ))
        })
    });

    let player = builder.player_inventory(&inventory);

    // Vanilla's data slot order: burn time left, burn time total, cook progress,
    // cook time total.
    let data = [(); DATA_COUNT].map(|()| builder.data_slot(0));

    builder.build(FurnaceKind {
        furnace_container: furnace_container.container_id(),
        block_pos: pos,
        world: Arc::clone(world),
        input,
        fuel,
        result,
        player_inventory: player,
        data,
    })
}

/// Per-menu furnace state: which slots are which, and the four progress values.
pub struct FurnaceKind {
    furnace_container: ContainerId,
    block_pos: BlockPos,
    world: Arc<World>,
    /// The slot holding what is being smelted.
    input: Section,
    /// The slot holding the fuel.
    fuel: Section,
    /// The slot holding what came out.
    result: Section,
    player_inventory: PlayerInventorySections,
    /// Burn time left, burn time total, cook progress, cook time total.
    data: [DataSlot; DATA_COUNT],
}

// SAFETY: This Steel-owned key uniquely identifies the concrete menu kind
// within the process.
unsafe impl DowncastType for FurnaceKind {
    const TYPE_KEY: DowncastTypeKey = DowncastTypeKey::new("steel:menu/furnace");
}

impl FurnaceKind {
    /// Copies the furnace's timers into the data slots the client reads.
    ///
    /// Vanilla polls its `ContainerData` once per tick from
    /// `AbstractContainerMenu.broadcastChanges`; Steel's menu tick is the same
    /// place in the loop.
    fn publish_progress(&mut self, behavior: &mut MenuBehavior, guard: &ContainerLockGuard) {
        let Some(container) = guard.get_typed::<FurnaceContainer>(self.furnace_container) else {
            return;
        };

        let values = [
            container.lit_time_remaining(),
            container.lit_total_time(),
            container.cooking_timer(),
            container.cooking_total_time(),
        ];
        for (slot, value) in self.data.iter().zip(values) {
            slot.set(behavior, value as i16);
        }
    }
}

impl MenuKind for FurnaceKind {
    fn on_open(
        &mut self,
        behavior: &mut MenuBehavior,
        guard: &mut ContainerLockGuard,
        _player: &Player,
    ) {
        self.publish_progress(behavior, guard);
    }

    fn on_tick(
        &mut self,
        behavior: &mut MenuBehavior,
        guard: &mut ContainerLockGuard,
        _player: &Player,
    ) {
        self.publish_progress(behavior, guard);
    }

    /// Returns true while the original furnace remains in range.
    fn still_valid(&self, _behavior: &MenuBehavior, player: &Player) -> bool {
        let state = self.world.get_block_state(self.block_pos);
        state.get_block() == &vanilla_blocks::FURNACE
            && player.is_within_block_interaction_range_with_buffer(self.block_pos, 4.0)
    }

    /// Vanilla `AbstractFurnaceMenu.quickMoveStack`.
    fn quick_move(
        &mut self,
        behavior: &mut MenuBehavior,
        guard: &mut ContainerLockGuard,
        slot_index: usize,
        player: &Player,
    ) -> Option<ItemStack> {
        let stack = behavior.slots().get(slot_index)?.get_item(guard).clone();
        if stack.is_empty() {
            return Some(ItemStack::empty());
        }

        let clicked = stack.clone();
        let mut remaining = stack;
        let inventory = self.player_inventory.all();
        let main = self.player_inventory.main();
        let hotbar = self.player_inventory.hotbar();

        let moved = if self.result.contains(slot_index) {
            behavior.move_item_stack_to(
                guard,
                slot_index,
                &mut remaining,
                inventory.start(),
                inventory.end(),
                FillDirection::Backward,
            )
        } else if self.input.contains(slot_index) || self.fuel.contains(slot_index) {
            behavior.move_item_stack_to(
                guard,
                slot_index,
                &mut remaining,
                inventory.start(),
                inventory.end(),
                FillDirection::Forward,
            )
        } else if can_smelt(&remaining) {
            behavior.move_item_stack_to(
                guard,
                slot_index,
                &mut remaining,
                self.input.start(),
                self.input.end(),
                FillDirection::Forward,
            )
        } else if is_fuel_or_bucket(&remaining) {
            behavior.move_item_stack_to(
                guard,
                slot_index,
                &mut remaining,
                self.fuel.start(),
                self.fuel.end(),
                FillDirection::Forward,
            )
        } else if main.contains(slot_index) {
            behavior.move_item_stack_to(
                guard,
                slot_index,
                &mut remaining,
                hotbar.start(),
                hotbar.end(),
                FillDirection::Forward,
            )
        } else if hotbar.contains(slot_index) {
            behavior.move_item_stack_to(
                guard,
                slot_index,
                &mut remaining,
                main.start(),
                main.end(),
                FillDirection::Forward,
            )
        } else {
            false
        };

        if !moved {
            return Some(ItemStack::empty());
        }

        behavior.update_quick_move_source(guard, slot_index, &remaining, &clicked);
        if remaining.count() == clicked.count() {
            return Some(ItemStack::empty());
        }

        if let Some(leftover) = behavior.slots()[slot_index].on_take(guard, &remaining, player) {
            player.add_item_or_drop_with_guard(guard, leftover);
        }

        Some(clicked)
    }
}

/// Whether a furnace has a recipe for this item, vanilla `canSmelt`.
fn can_smelt(stack: &ItemStack) -> bool {
    REGISTRY.recipes.find_smelting_recipe(stack).is_some()
}

/// What the fuel slot accepts, vanilla `FurnaceFuelSlot.mayPlace`.
fn is_fuel_or_bucket(stack: &ItemStack) -> bool {
    fuel_values().is_fuel(stack) || stack.is(&vanilla_items::BUCKET)
}

/// The fuel slot: fuel or a single bucket.
struct FurnaceFuelSlot {
    base: NormalSlot,
}

// SAFETY: This key uniquely identifies Steel's furnace fuel slot.
unsafe impl DowncastType for FurnaceFuelSlot {
    const TYPE_KEY: DowncastTypeKey = DowncastTypeKey::new("steel:slot/furnace_fuel");
}

impl FurnaceFuelSlot {
    fn new(container: ContainerRef, index: usize) -> Self {
        Self {
            base: NormalSlot::new(container, index),
        }
    }
}

impl Slot for FurnaceFuelSlot {
    fn storage(&self) -> &SlotStorage {
        self.base.storage()
    }

    fn get_item<'a>(&self, guard: &'a ContainerLockGuard) -> &'a ItemStack {
        self.base.get_item(guard)
    }

    fn get_item_mut<'a>(&self, guard: &'a mut ContainerLockGuard) -> &'a mut ItemStack {
        self.base.get_item_mut(guard)
    }

    fn set_item(&self, guard: &mut ContainerLockGuard, stack: ItemStack) {
        self.base.set_item(guard, stack);
    }

    fn may_place(&self, stack: &ItemStack) -> bool {
        is_fuel_or_bucket(stack)
    }

    fn get_max_stack_size(&self, guard: &ContainerLockGuard) -> i32 {
        self.base.get_max_stack_size(guard)
    }

    /// Vanilla keeps a lone bucket in the fuel slot so the filled one from a
    /// wet sponge has somewhere to go.
    fn get_max_stack_size_for_item(&self, guard: &ContainerLockGuard, stack: &ItemStack) -> i32 {
        if stack.is(&vanilla_items::BUCKET) {
            return 1;
        }
        self.base.get_max_stack_size_for_item(guard, stack)
    }

    fn set_changed(&self, guard: &mut ContainerLockGuard) {
        self.base.set_changed(guard);
    }

    fn get_container_slot(&self) -> usize {
        self.base.get_container_slot()
    }
}

/// The result slot: take-only, and taking from it pays out the experience.
struct FurnaceResultSlot {
    base: NormalSlot,
    world: Arc<World>,
    block_pos: BlockPos,
}

// SAFETY: This key uniquely identifies Steel's furnace result slot.
unsafe impl DowncastType for FurnaceResultSlot {
    const TYPE_KEY: DowncastTypeKey = DowncastTypeKey::new("steel:slot/furnace_result");
}

impl FurnaceResultSlot {
    fn new(container: ContainerRef, index: usize, world: Arc<World>, block_pos: BlockPos) -> Self {
        Self {
            base: NormalSlot::new(container, index),
            world,
            block_pos,
        }
    }
}

impl Slot for FurnaceResultSlot {
    fn storage(&self) -> &SlotStorage {
        self.base.storage()
    }

    fn get_item<'a>(&self, guard: &'a ContainerLockGuard) -> &'a ItemStack {
        self.base.get_item(guard)
    }

    fn get_item_mut<'a>(&self, guard: &'a mut ContainerLockGuard) -> &'a mut ItemStack {
        self.base.get_item_mut(guard)
    }

    fn set_item(&self, guard: &mut ContainerLockGuard, stack: ItemStack) {
        self.base.set_item(guard, stack);
    }

    fn may_place(&self, _stack: &ItemStack) -> bool {
        false
    }

    fn get_max_stack_size(&self, guard: &ContainerLockGuard) -> i32 {
        self.base.get_max_stack_size(guard)
    }

    /// Vanilla `FurnaceResultSlot.checkTakeAchievements`: the experience for
    /// everything smelted so far pops out with the first item taken.
    fn on_take(
        &self,
        guard: &mut ContainerLockGuard,
        _stack: &ItemStack,
        player: &Player,
    ) -> Option<ItemStack> {
        let container_id = self.base.container_ref().container_id();
        let recipes_used = guard
            .get_typed_mut::<FurnaceContainer>(container_id)
            .map(FurnaceContainer::take_recipes_used)
            .unwrap_or_default();

        self.set_changed(guard);

        if !recipes_used.is_empty() {
            let (x, y, z) = self.block_pos.get_center();
            let world = Arc::clone(&self.world);
            let _ = player;
            guard.run_unlocked(|| {
                award_smelting_experience(&world, DVec3::new(x, y, z), recipes_used);
            });
        }

        None
    }

    fn set_changed(&self, guard: &mut ContainerLockGuard) {
        self.base.set_changed(guard);
    }

    fn get_container_slot(&self) -> usize {
        self.base.get_container_slot()
    }
}

/// Panics loudly if the furnace's slot layout ever drifts from vanilla's.
const _: () = assert!(
    FURNACE_SLOTS == 3 && SLOT_INPUT == 0 && SLOT_FUEL == 1 && SLOT_RESULT == 2,
    "the furnace menu lays out its sections in vanilla's slot order"
);

#[cfg(test)]
mod tests;
