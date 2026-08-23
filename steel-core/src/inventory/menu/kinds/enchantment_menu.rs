//! Enchanting table menu, vanilla `EnchantmentMenu`.

use std::sync::Arc;

use steel_protocol::packets::game::SoundSource;
use steel_registry::{
    REGISTRY, RegistryExt as _, TaggedRegistryExt as _,
    blocks::block_state_ext::BlockStateExt as _, enchantment::EnchantmentRef, sound_events,
    vanilla_block_tags::BlockTag, vanilla_blocks, vanilla_custom_stats, vanilla_items,
    vanilla_menu_types,
};
use steel_utils::{
    BlockPos, DowncastType, DowncastTypeKey,
    locks::{IntoShared, Shared},
    random::{Random as _, legacy_random::LegacyRandom},
};

use crate::{
    enchantment_generation::{
        EnchantmentInstance, enchanting_table_candidates, enchantment_cost, select_enchantments,
    },
    inventory::{
        lock::ContainerRef,
        prelude::*,
        slots::{NormalSlot, SlotStorage},
    },
    player::player_inventory::PlayerInventory,
    world::World,
};

/// The three offers an enchanting table shows.
const OFFER_COUNT: usize = 3;
/// Data slot value standing for "no clue known", vanilla's `-1`.
const NO_CLUE: i16 = -1;

/// Builds the enchanting table menu.
///
/// `seed` is the player's enchantment seed, which fixes the offers until they
/// enchant something.
#[must_use]
pub fn enchantment(
    inventory: Shared<PlayerInventory>,
    container_id: u8,
    pos: BlockPos,
    world: &Arc<World>,
    seed: i32,
) -> Menu {
    let enchant_container = SimpleContainer::new(2).into_shared();

    let mut builder = MenuBuilder::new(&vanilla_menu_types::ENCHANTMENT, container_id);

    let mut container_slots = builder.split(enchant_container.clone());
    let item = builder.section_with(
        &mut container_slots,
        1,
        SectionKind::custom(|container, index| {
            Box::new(EnchantmentInputSlot::new(container.clone(), index))
        }),
    );
    let lapis = builder.section_with(
        &mut container_slots,
        1,
        SectionKind::restricted(|_, stack| stack.is(&vanilla_items::LAPIS_LAZULI)),
    );

    let player = builder.player_inventory(&inventory);

    // Vanilla's data slot order: the three costs, the seed, the three
    // enchantment clues, then the three level clues.
    let costs = [(); OFFER_COUNT].map(|()| builder.data_slot(0));
    let seed_slot = builder.data_slot(client_seed(seed));
    let enchantment_clue = [(); OFFER_COUNT].map(|()| builder.data_slot(NO_CLUE));
    let level_clue = [(); OFFER_COUNT].map(|()| builder.data_slot(NO_CLUE));

    builder.drain(item);
    builder.drain(lapis);

    builder.build(EnchantmentKind {
        enchant_container,
        block_pos: pos,
        world: Arc::clone(world),
        item,
        lapis,
        player_inventory: player,
        costs,
        seed_slot,
        enchantment_clue,
        level_clue,
        seed,
        offer_costs: [0; OFFER_COUNT],
        candidates: enchanting_table_candidates(),
    })
}

/// The seed as the client sees it: the wire carries a short.
const fn client_seed(seed: i32) -> i16 {
    let [low, high, _, _] = seed.to_le_bytes();
    i16::from_le_bytes([low, high])
}

/// Per-menu enchanting table state: the two inputs, the offers and the seed
/// they were rolled from.
pub struct EnchantmentKind {
    /// The item and lapis slots.
    enchant_container: Shared<SimpleContainer>,
    block_pos: BlockPos,
    world: Arc<World>,
    /// The item being enchanted.
    item: Section,
    /// The lapis payment.
    lapis: Section,
    player_inventory: PlayerInventorySections,
    /// Level costs of the three offers, as the client sees them.
    costs: [DataSlot; OFFER_COUNT],
    /// The seed the client predicts the offers from.
    seed_slot: DataSlot,
    /// Registry ids of the enchantment each offer reveals.
    enchantment_clue: [DataSlot; OFFER_COUNT],
    /// Levels of the enchantment each offer reveals.
    level_clue: [DataSlot; OFFER_COUNT],
    /// The full seed; `seed_slot` only carries its low 16 bits.
    seed: i32,
    /// Server-side copy of the offer costs, which the button click charges.
    offer_costs: [i32; OFFER_COUNT],
    /// The enchantments this table may offer.
    candidates: Vec<EnchantmentRef>,
}

// SAFETY: This Steel-owned key uniquely identifies the concrete menu kind
// within the process.
unsafe impl DowncastType for EnchantmentKind {
    const TYPE_KEY: DowncastTypeKey = DowncastTypeKey::new("steel:menu/enchantment");
}

impl EnchantmentKind {
    /// Clears the three offers, vanilla's else branch of `slotsChanged`.
    fn clear_offers(&mut self, behavior: &mut MenuBehavior) {
        for offer in 0..OFFER_COUNT {
            self.offer_costs[offer] = 0;
            self.costs[offer].set(behavior, 0);
            self.enchantment_clue[offer].set(behavior, NO_CLUE);
            self.level_clue[offer].set(behavior, NO_CLUE);
        }
    }

    /// Rolls the three offers for the item currently in the table.
    fn roll_offers(&mut self, behavior: &mut MenuBehavior, stack: &ItemStack) {
        let bookshelves = self.count_bookshelves();
        let mut random = LegacyRandom::from_seed(self.seed as u64);

        for offer in 0..OFFER_COUNT {
            let mut cost = enchantment_cost(&mut random, offer, bookshelves, stack);
            self.enchantment_clue[offer].set(behavior, NO_CLUE);
            self.level_clue[offer].set(behavior, NO_CLUE);
            if cost < offer as i32 + 1 {
                cost = 0;
            }
            self.offer_costs[offer] = cost;
            self.costs[offer].set(behavior, cost as i16);
        }

        // Vanilla draws the clues in a second pass, so every cost is rolled
        // from the shared random before any clue consumes from it.
        for offer in 0..OFFER_COUNT {
            if self.offer_costs[offer] <= 0 {
                continue;
            }

            let offers = self.enchantment_list(stack, offer, self.offer_costs[offer]);
            if offers.is_empty() {
                continue;
            }

            let picked = offers[random.next_i32_bounded(offers.len() as i32) as usize];
            let clue = REGISTRY
                .enchantments
                .id_from_key(&picked.enchantment.key)
                .unwrap_or_default();
            self.enchantment_clue[offer].set(behavior, clue as i16);
            self.level_clue[offer].set(behavior, picked.level as i16);
        }
    }

    /// The enchantments offer `offer` would apply, vanilla
    /// `EnchantmentMenu.getEnchantmentList`.
    ///
    /// The seed is per offer, so an offer stays the same whether it is being
    /// previewed as a clue or actually applied.
    fn enchantment_list(
        &self,
        stack: &ItemStack,
        offer: usize,
        cost: i32,
    ) -> Vec<EnchantmentInstance> {
        let mut random = LegacyRandom::from_seed(self.seed.wrapping_add(offer as i32) as u64);
        let mut offers = select_enchantments(&mut random, stack, cost, &self.candidates);

        // Books get one of their rolled enchantments taken away again.
        if stack.is(&vanilla_items::BOOK) && offers.len() > 1 {
            offers.remove(random.next_i32_bounded(offers.len() as i32) as usize);
        }

        offers
    }

    /// Counts the bookshelves powering this table, vanilla
    /// `EnchantingTableBlock.isValidBookShelf` over `BOOKSHELF_OFFSETS`.
    fn count_bookshelves(&self) -> i32 {
        bookshelf_offsets()
            .filter(|&(x, y, z)| {
                let bookshelf = self.world.get_block_state(self.block_pos.offset(x, y, z));
                if !REGISTRY
                    .blocks
                    .is_in_tag(bookshelf.get_block(), &BlockTag::ENCHANTMENT_POWER_PROVIDER)
                {
                    return false;
                }

                // The shelf only counts when nothing blocks the line of sight
                // between it and the table.
                let between = self
                    .world
                    .get_block_state(self.block_pos.offset(x / 2, y, z / 2));
                REGISTRY.blocks.is_in_tag(
                    between.get_block(),
                    &BlockTag::ENCHANTMENT_POWER_TRANSMITTER,
                )
            })
            .count() as i32
    }

    /// Whether the player can pay for offer `offer`, vanilla's guard clauses in
    /// `clickMenuButton`.
    fn can_afford(&self, guard: &ContainerLockGuard, offer: usize, player: &Player) -> bool {
        let level_cost = offer as i32 + 1;
        let container = self.container(guard);
        let (stack, currency) = (container.get_item(0), container.get_item(1));

        if (currency.is_empty() || currency.count() < level_cost)
            && !player.has_infinite_materials()
        {
            return false;
        }
        if self.offer_costs[offer] <= 0 || stack.is_empty() {
            return false;
        }

        let level = player.experience.lock().level();
        (level >= level_cost && level >= self.offer_costs[offer]) || player.has_infinite_materials()
    }

    /// Applies offer `offer` to the item in the table.
    fn apply_offer(&mut self, guard: &mut ContainerLockGuard, offer: usize, player: &Player) {
        let level_cost = offer as i32 + 1;
        let stack = self.container(guard).get_item(0).clone();
        let offers = self.enchantment_list(&stack, offer, self.offer_costs[offer]);
        if offers.is_empty() {
            return;
        }

        player.on_enchantment_performed(level_cost);

        let container = self.container_mut(guard);
        let enchanted = container.get_item_mut(0);
        if enchanted.is(&vanilla_items::BOOK) {
            enchanted.set_item(&vanilla_items::ENCHANTED_BOOK.key);
        }
        for instance in offers {
            enchanted.upgrade_enchantment(instance.enchantment.key.clone(), instance.level);
        }

        let currency = container.get_item_mut(1);
        if !player.has_infinite_materials() {
            currency.shrink(level_cost);
        }
        if currency.is_empty() {
            container.set_item(1, ItemStack::empty());
        }
        container.set_changed();

        player.award_custom_stat(&vanilla_custom_stats::ENCHANT_ITEM);
        // TODO: Vanilla also fires the `enchanted_item` criterion trigger here,
        // which Steel has no criteria system for yet.
    }

    /// The table's own container.
    fn container<'a>(&self, guard: &'a ContainerLockGuard) -> &'a SimpleContainer {
        guard
            .get_typed::<SimpleContainer>(ContainerId::from_arc(&self.enchant_container))
            .expect("the enchanting table's container is always locked by its own menu")
    }

    /// The table's own container, mutably.
    fn container_mut<'a>(&self, guard: &'a mut ContainerLockGuard) -> &'a mut SimpleContainer {
        guard
            .get_typed_mut::<SimpleContainer>(ContainerId::from_arc(&self.enchant_container))
            .expect("the enchanting table's container is always locked by its own menu")
    }
}

impl MenuKind for EnchantmentKind {
    /// Rolls the offers for whatever now sits in the table's item slot.
    fn slots_changed(
        &mut self,
        behavior: &mut MenuBehavior,
        guard: &mut ContainerLockGuard,
        _player: &Player,
    ) {
        let stack = self.container(guard).get_item(0).clone();
        if stack.is_empty() || !stack.is_enchantable() {
            self.clear_offers(behavior);
            return;
        }

        self.roll_offers(behavior, &stack);
    }

    /// Applies the offer the player clicked, vanilla `clickMenuButton`.
    fn on_button_click(
        &mut self,
        behavior: &mut MenuBehavior,
        button_id: i32,
        player: &Player,
    ) -> bool {
        let Ok(offer) = usize::try_from(button_id) else {
            return false;
        };
        if offer >= OFFER_COUNT {
            log::debug!(
                "{} pressed invalid enchanting button id: {button_id}",
                player.gameprofile.name
            );
            return false;
        }

        {
            let mut guard = behavior.lock_all_containers();
            if !self.can_afford(&guard, offer, player) {
                return false;
            }

            self.apply_offer(&mut guard, offer, player);

            // The offers are rolled again from the seed the enchant just
            // replaced, so the next three are already different.
            self.seed = player.enchantment_seed();
            self.seed_slot.set(behavior, client_seed(self.seed));
            let stack = self.container(&guard).get_item(0).clone();
            if stack.is_empty() || !stack.is_enchantable() {
                self.clear_offers(behavior);
            } else {
                self.roll_offers(behavior, &stack);
            }
        }

        self.world.play_sound(
            &sound_events::BLOCK_ENCHANTMENT_TABLE_USE,
            SoundSource::Blocks,
            self.block_pos,
            1.0,
            rand::random::<f32>().mul_add(0.1, 0.9),
            None,
        );
        behavior.broadcast_changes(&player.connection);
        true
    }

    /// Returns true while the original table remains in range.
    fn still_valid(&self, _behavior: &MenuBehavior, player: &Player) -> bool {
        let state = self.world.get_block_state(self.block_pos);
        state.get_block() == &vanilla_blocks::ENCHANTING_TABLE
            && player.is_within_block_interaction_range_with_buffer(self.block_pos, 4.0)
    }

    /// Vanilla `EnchantmentMenu.quickMoveStack`: both table slots empty into the
    /// player inventory, lapis goes to the payment slot, and anything else goes
    /// one item at a time into the item slot.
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

        let moved = if self.item.contains(slot_index) || self.lapis.contains(slot_index) {
            behavior.move_item_stack_to(
                guard,
                slot_index,
                &mut remaining,
                inventory.start(),
                inventory.end(),
                FillDirection::Backward,
            )
        } else if remaining.is(&vanilla_items::LAPIS_LAZULI) {
            behavior.move_item_stack_to(
                guard,
                slot_index,
                &mut remaining,
                self.lapis.start(),
                self.lapis.end(),
                FillDirection::Backward,
            )
        } else {
            let item_slot = &behavior.slots()[self.item.start()];
            if item_slot.has_item(guard) || !item_slot.may_place(&remaining) {
                return Some(ItemStack::empty());
            }

            // The item slot holds one item, so only one moves in.
            let single = remaining.copy_with_count(1);
            remaining.shrink(1);
            let previous = item_slot.get_item(guard).clone();
            item_slot.set_by_player(guard, single, &previous);
            true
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

/// Vanilla `EnchantingTableBlock.BOOKSHELF_OFFSETS`: the two-block-tall ring
/// two blocks out from the table.
fn bookshelf_offsets() -> impl Iterator<Item = (i32, i32, i32)> {
    (-2_i32..=2)
        .flat_map(|x| (0_i32..=1).flat_map(move |y| (-2_i32..=2).map(move |z| (x, y, z))))
        .filter(|&(x, _, z)| x.abs() == 2 || z.abs() == 2)
}

/// The table's item slot: it takes anything, but only one at a time.
struct EnchantmentInputSlot {
    base: NormalSlot,
}

// SAFETY: This key uniquely identifies Steel's enchanting table input slot.
unsafe impl DowncastType for EnchantmentInputSlot {
    const TYPE_KEY: DowncastTypeKey = DowncastTypeKey::new("steel:slot/enchantment_input");
}

impl EnchantmentInputSlot {
    fn new(container: ContainerRef, index: usize) -> Self {
        Self {
            base: NormalSlot::new(container, index),
        }
    }
}

impl Slot for EnchantmentInputSlot {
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

    fn get_max_stack_size(&self, _guard: &ContainerLockGuard) -> i32 {
        1
    }

    fn set_changed(&self, guard: &mut ContainerLockGuard) {
        self.base.set_changed(guard);
    }

    fn get_container_slot(&self) -> usize {
        self.base.get_container_slot()
    }
}

#[cfg(test)]
mod tests;
