use std::io::Cursor;
use std::sync::Arc;

use glam::DVec3;
use steel_protocol::packet_traits::EncodedPacket;
use steel_registry::packets::play::C_SET_ENTITY_MOTION;
use steel_registry::{init_vanilla_registry, vanilla_attributes};
use steel_utils::codec::{LpVec3, VarInt};
use steel_utils::locks::SyncMutex;
use steel_utils::serial::ReadFrom as _;
use steel_utils::{ChunkPos, types::GameType};

use crate::behavior::init_behaviors;
use crate::entity::{Entity as _, LivingEntity as _, SharedEntity};
use crate::player::Player;
use crate::player::connection::PlayerConnection;
use crate::test_support::{
    TestConnection, TestPlayerBuilder, fresh_test_world, insert_ready_full_chunk,
};
use steel_utils::BlockPos;

/// Packets the target's client received.
type SentPackets = Arc<SyncMutex<Vec<EncodedPacket>>>;

/// Ticks needed for a bare hand to recharge past vanilla's full-strength gate.
const FULL_STRENGTH_TICKS: usize = 30;

/// Two players standing one block apart, the attacker looking at the target.
fn pvp_pair(key: &'static str) -> (Arc<Player>, Arc<Player>, SentPackets) {
    init_vanilla_registry();
    init_behaviors();
    let world = fresh_test_world(key);
    insert_ready_full_chunk(&world, ChunkPos::from_block_pos(BlockPos::new(8, 64, 8)));

    let attacker = TestPlayerBuilder::new(Arc::clone(&world), "Attacker", 1).build();
    attacker
        .base()
        .set_position_local(DVec3::new(8.5, 64.0, 8.5));
    // Yaw zero looks towards positive Z, so the target is pushed that way.
    attacker.base().set_rotation((0.0, 0.0));
    attacker.restore_game_modes(GameType::Survival, None);
    attacker.set_client_loaded(true);

    let sent_packets = Arc::new(SyncMutex::new(Vec::new()));
    let target = TestPlayerBuilder::new(Arc::clone(&world), "Target", 2)
        .connection(Arc::new(PlayerConnection::Other(Box::new(
            TestConnection::recording(Arc::clone(&sent_packets)),
        ))))
        .build();
    target.base().set_position_local(DVec3::new(8.5, 64.0, 9.5));
    target.restore_game_modes(GameType::Survival, None);
    // Vanilla keeps a player invulnerable until their client reports the world
    // loaded, so a test fight has to get past that first.
    target.set_client_loaded(true);

    assert!(world.players.insert(Arc::clone(&attacker)));
    assert!(world.players.insert(Arc::clone(&target)));

    (attacker, target, sent_packets)
}

/// Reads the velocity out of the last set-entity-motion packet for `entity_id`.
fn last_motion(packets: &[EncodedPacket], entity_id: i32) -> DVec3 {
    let mut velocity = None;
    for packet in packets {
        let mut cursor = Cursor::new(packet.encoded_data.as_slice());
        let (Ok(_length), Ok(packet_id)) = (VarInt::read(&mut cursor), VarInt::read(&mut cursor))
        else {
            continue;
        };
        if packet_id.0 != C_SET_ENTITY_MOTION {
            continue;
        }
        let (Ok(packet_entity_id), Ok(motion)) =
            (VarInt::read(&mut cursor), LpVec3::read(&mut cursor))
        else {
            continue;
        };
        if packet_entity_id.0 == entity_id {
            velocity = Some(motion.0);
        }
    }

    velocity.expect("a knocked back player should be sent their new velocity")
}

/// The wire format rounds the velocity, so parity is checked to this much.
fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < 1.0e-3,
        "{what}: expected {expected}, got {actual}"
    );
}

#[test]
fn a_sprint_hit_sends_the_target_vanilla_knockback() {
    let (attacker, target, sent_packets) = pvp_pair("pvp_sprint_knockback");
    for _ in 0..FULL_STRENGTH_TICKS {
        attacker.tick_attack_strength();
    }
    attacker.set_sprinting(true);

    let target_entity: SharedEntity = target.clone();
    assert!(attacker.attack(&target_entity));

    // Vanilla lands two impulses: 0.4 from the damage itself, then 0.5 for the
    // sprint hit. Each one halves what the target already had, so the second
    // leaves 0.4 / 2 + 0.5 straight away from the attacker.
    let velocity = last_motion(&sent_packets.lock(), target.id());
    assert_close(velocity.x, 0.0, "sideways knockback");
    assert_close(velocity.z, 0.7, "knockback away from the attacker");
}

#[test]
fn a_walking_hit_sends_only_the_damage_knockback() {
    let (attacker, target, sent_packets) = pvp_pair("pvp_walking_knockback");
    for _ in 0..FULL_STRENGTH_TICKS {
        attacker.tick_attack_strength();
    }

    let target_entity: SharedEntity = target.clone();
    assert!(attacker.attack(&target_entity));

    // Without the sprint bonus a player's attack knockback attribute is zero,
    // so only the 0.4 from taking damage moves the target.
    let velocity = last_motion(&sent_packets.lock(), target.id());
    assert_close(velocity.x, 0.0, "sideways knockback");
    assert_close(velocity.z, 0.4, "knockback away from the attacker");
}

#[test]
fn knockback_resistance_takes_the_hit_out_of_the_impulse() {
    let (attacker, target, sent_packets) = pvp_pair("pvp_knockback_resistance");
    target
        .attributes()
        .lock()
        .set_base_value(vanilla_attributes::KNOCKBACK_RESISTANCE, 0.5);
    for _ in 0..FULL_STRENGTH_TICKS {
        attacker.tick_attack_strength();
    }
    attacker.set_sprinting(true);

    let target_entity: SharedEntity = target.clone();
    assert!(attacker.attack(&target_entity));

    // Half resistance halves both impulses: 0.2 from the damage, then
    // 0.2 / 2 + 0.25.
    let velocity = last_motion(&sent_packets.lock(), target.id());
    assert_close(velocity.z, 0.35, "resisted knockback");
}

#[test]
fn the_attackers_own_sprint_stops_and_slows_on_a_hit() {
    let (attacker, target, _sent_packets) = pvp_pair("pvp_attacker_slowdown");
    for _ in 0..FULL_STRENGTH_TICKS {
        attacker.tick_attack_strength();
    }
    attacker.set_sprinting(true);
    attacker.base().set_velocity(DVec3::new(1.0, 0.0, 1.0));

    let target_entity: SharedEntity = target.clone();
    assert!(attacker.attack(&target_entity));

    // Vanilla drops the attacker out of a sprint and cuts their horizontal
    // speed to 60% on a knockback hit.
    assert!(!attacker.is_sprinting());
    assert_close(attacker.velocity().x, 0.6, "attacker speed after the hit");
    assert_close(attacker.velocity().z, 0.6, "attacker speed after the hit");
}
