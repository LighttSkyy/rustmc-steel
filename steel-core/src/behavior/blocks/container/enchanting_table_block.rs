//! Enchanting table block behavior implementation.
//!
//! Opens the enchanting menu when right-clicked.

use std::sync::Arc;

use steel_macros::block_behavior;
use steel_registry::blocks::BlockRef;
use steel_utils::{BlockPos, BlockStateId, translations};
use text_components::TextComponent;

use crate::behavior::InventoryAccess;
use crate::behavior::block::BlockBehavior;
use crate::behavior::context::{BlockHitResult, BlockPlaceContext, InteractionResult};
use crate::inventory::menu::kinds::enchantment;
use crate::player::Player;
use crate::world::World;

/// Behavior for the enchanting table block.
#[block_behavior]
pub struct EnchantingTableBlock {
    block: BlockRef,
}

impl EnchantingTableBlock {
    /// Creates a new enchanting table block behavior.
    #[must_use]
    pub const fn new(block: BlockRef) -> Self {
        Self { block }
    }
}

impl BlockBehavior for EnchantingTableBlock {
    fn get_state_for_placement(&self, _context: &BlockPlaceContext<'_>) -> Option<BlockStateId> {
        Some(self.block.default_state())
    }

    fn use_without_item(
        &self,
        _state: BlockStateId,
        _world: &Arc<World>,
        pos: BlockPos,
        player: &Player,
        _hit_result: &BlockHitResult,
        _inv: &mut InventoryAccess,
    ) -> InteractionResult {
        let inventory = player.inventory.clone();
        // TODO: Vanilla titles the menu from the table's block entity, so a
        // renamed table keeps its name. Steel has no enchanting table block
        // entity yet, which also costs the animated book.
        player.open_menu(
            TextComponent::translated(translations::CONTAINER_ENCHANT.msg()),
            move |context| {
                let seed = context.player.enchantment_seed();
                enchantment(inventory, context.container_id, pos, context.world, seed)
            },
        );
        InteractionResult::Success
    }
}
