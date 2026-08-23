use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use steel_protocol::packet_traits::{CompressionInfo, EncodedPacket};
use steel_utils::locks::SyncMutex;
use text_components::TextComponent;

use crate::player::connection::NetworkConnection;

#[derive(Default)]
pub(crate) struct TestConnection {
    closed: AtomicBool,
    sent_packets: Arc<SyncMutex<Vec<EncodedPacket>>>,
}

impl TestConnection {
    /// Creates a connection that records everything sent to it into
    /// `sent_packets`, so a test can read the wire the client would see.
    pub(crate) fn recording(sent_packets: Arc<SyncMutex<Vec<EncodedPacket>>>) -> Self {
        Self {
            closed: AtomicBool::new(false),
            sent_packets,
        }
    }
}

impl NetworkConnection for TestConnection {
    fn compression(&self) -> Option<CompressionInfo> {
        None
    }

    fn send_encoded(&self, packet: EncodedPacket) {
        self.sent_packets.lock().push(packet);
    }

    fn send_encoded_bundle(&self, packets: Vec<EncodedPacket>) {
        self.sent_packets.lock().extend(packets);
    }

    fn disconnect_with_reason(&self, _reason: TextComponent) {
        self.close();
    }

    fn tick(&self) {}

    fn latency(&self) -> i32 {
        0
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
}
