//! A loopback UDP relay between the load bots and one zone host (#1359): it counts the real
//! UDP bytes each way (QUIC, TLS and session framing included) and can hold every datagram
//! for a fixed one-way delay and drop a seeded share of them, like `tc netem` on a link.
//! Unlike netem it needs no privileges; QUIC sees the delay and loss as on a real path, so
//! its acknowledgements, retransmissions of the reliable control streams and congestion
//! control all react. It adds no jitter or reordering.
//!
//! One relay listens per upstream host. Each bot's socket gets its own upstream socket, so
//! the host still sees one UDP peer per client.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::{Mutex, mpsc};
use tokio::time::Instant;

/// The impairment of one direction of every relayed flow.
#[derive(Clone, Copy, Debug)]
pub struct Impairment {
    pub delay: Duration,
    /// Share of datagrams dropped, `0.0..1.0`.
    pub loss: f64,
}

#[derive(Debug, Default)]
pub struct Counters {
    pub up_bytes: AtomicU64,
    pub up_datagrams: AtomicU64,
    pub down_bytes: AtomicU64,
    pub down_datagrams: AtomicU64,
    pub dropped: AtomicU64,
}

/// Datagrams waiting for their due time, in send order.
type Queue = mpsc::UnboundedSender<(Instant, Vec<u8>)>;

/// A running relay: bots connect to `address` instead of the host.
pub struct Relay {
    pub address: SocketAddr,
    pub counters: Arc<Counters>,
}

/// A small seeded generator (SplitMix64) for loss decisions.
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0.0..1.0`.
    pub fn unit(&mut self) -> f64 {
        // 53 random mantissa bits; exact in f64.
        #[allow(clippy::cast_precision_loss)]
        let value = (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64;
        value
    }
}

/// Sends what `queue` hands it once each datagram's due time comes; constant delay keeps
/// the order.
async fn deliver(
    socket: Arc<UdpSocket>,
    destination: Option<SocketAddr>,
    mut queue: mpsc::UnboundedReceiver<(Instant, Vec<u8>)>,
) {
    while let Some((due, datagram)) = queue.recv().await {
        tokio::time::sleep_until(due).await;
        // A datagram to a dead host (crashed, restarting) is lost, as on a real path; the flow
        // stays, so the client's next connection reaches the recovered host.
        let _ = match destination {
            Some(address) => socket.send_to(&datagram, address).await,
            None => socket.send(&datagram).await,
        };
    }
}

/// Starts a relay to `upstream` on a free loopback port.
pub async fn start(
    upstream: SocketAddr,
    impairment: Impairment,
    seed: u64,
) -> std::io::Result<Relay> {
    let listener = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
    let address = listener.local_addr()?;
    let counters = Arc::new(Counters::default());
    let rng = Arc::new(Mutex::new(Rng(seed)));
    let flows: Arc<Mutex<HashMap<SocketAddr, Queue>>> = Arc::default();
    let task_counters = Arc::clone(&counters);
    tokio::spawn(async move {
        let mut buffer = vec![0_u8; 65_536];
        loop {
            let Ok((length, client)) = listener.recv_from(&mut buffer).await else {
                return;
            };
            let datagram = buffer[..length].to_vec();
            task_counters
                .up_bytes
                .fetch_add(length as u64, Ordering::Relaxed);
            task_counters.up_datagrams.fetch_add(1, Ordering::Relaxed);
            if impairment.loss > 0.0 && rng.lock().await.unit() < impairment.loss {
                task_counters.dropped.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let mut flows = flows.lock().await;
            let sender = if let Some(sender) = flows.get(&client) {
                sender.clone()
            } else {
                let Ok(socket) = UdpSocket::bind("127.0.0.1:0").await else {
                    continue;
                };
                if socket.connect(upstream).await.is_err() {
                    continue;
                }
                let socket = Arc::new(socket);
                let (up, up_queue) = mpsc::unbounded_channel();
                tokio::spawn(deliver(Arc::clone(&socket), None, up_queue));
                let (down, down_queue) = mpsc::unbounded_channel();
                tokio::spawn(deliver(Arc::clone(&listener), Some(client), down_queue));
                let counters = Arc::clone(&task_counters);
                let rng = Arc::clone(&rng);
                tokio::spawn(async move {
                    let mut buffer = vec![0_u8; 65_536];
                    loop {
                        let length = match socket.recv(&mut buffer).await {
                            Ok(length) => length,
                            // The ICMP refusal of a host that is down: keep the flow.
                            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                                continue;
                            }
                            Err(_) => return,
                        };
                        counters
                            .down_bytes
                            .fetch_add(length as u64, Ordering::Relaxed);
                        counters.down_datagrams.fetch_add(1, Ordering::Relaxed);
                        if impairment.loss > 0.0 && rng.lock().await.unit() < impairment.loss {
                            counters.dropped.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        let due = Instant::now() + impairment.delay;
                        if down.send((due, buffer[..length].to_vec())).is_err() {
                            return;
                        }
                    }
                });
                flows.insert(client, up.clone());
                up
            };
            let _ = sender.send((Instant::now() + impairment.delay, datagram));
        }
    });
    Ok(Relay { address, counters })
}
