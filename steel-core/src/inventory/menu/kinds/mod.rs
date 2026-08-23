//! Vanilla menu kind implementations.

mod anvil_menu;
mod basic_menu;
mod chest_menu;
mod crafting_menu;
mod enchantment_menu;
mod furnace_menu;
mod inventory_menu;

pub use anvil_menu::{AnvilKind, anvil};
pub use basic_menu::BasicKind;
pub use chest_menu::{
    ChestKind, ContainerLid, DoubleChestKind, chest, chest_with_lid, double_chest,
};
pub use crafting_menu::{CraftingKind, crafting};
pub use enchantment_menu::{EnchantmentKind, enchantment};
pub use furnace_menu::{FurnaceKind, furnace};
pub use inventory_menu::{INVENTORY_MENU_CONTAINER_ID, InventoryKind, inventory_menu};
