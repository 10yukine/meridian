//! Optional cosmetics in an explicitly published integrated world. The player's
//! authenticated GameProfile, texture properties, login and game state never change.
use super::{Game, LanHost};
use horizon_client::{
    lan::skin_relay::SkinRelay,
    raw_payloads::{self, Endpoint, Transport, connection::Epoch},
};
use horizon_protocol::lan_skin::{self as wire, Arms, ServerAppearance};
use mod_api::{PayloadBytes, PayloadId};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_PEERS: usize = 65; // 64 guests plus the memory owner
const BURST: usize = 4; // at most four 16-KiB updates per level tick

/// A conservative local-scope allowlist. A saved hostname or publicly routable
/// address must not gain a cosmetic exchange by posing as a discovered LAN game.
fn local_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local(),
        std::net::IpAddr::V6(v) => v.to_ipv4_mapped().map_or_else(
            || v.is_loopback() || v.is_unique_local() || v.is_unicast_link_local(),
            |v| local_ip(v.into()),
        ),
    }
}
pub(in crate::game) fn discovered_local(address: &str) -> bool {
    address
        .parse::<std::net::SocketAddr>()
        .map(|a| a.ip())
        .or_else(|_| address.parse::<std::net::IpAddr>())
        .is_ok_and(local_ip)
}
fn play_epoch(t: &Transport) -> Option<Arc<Epoch>> {
    raw_payloads::negotiated(t, wire::CHANNEL)
        .then(|| t.epoch())
        .flatten()
        .filter(|e| e.active())
}
fn encoded_local_offer(account: Option<u128>) -> Option<Vec<u8>> {
    // Local file/cache only. Never resolves a player name or requests a skin URL.
    let (rgba, slim) = match account {
        Some(uuid) => {
            let home = std::env::var_os("HORIZON_HOME")?;
            horizon_client::skins::cached_lan_skin(std::path::Path::new(&home), uuid)?
        }
        None => horizon_client::skins::offline_skin()?.clone(),
    };
    let mut out = vec![0; wire::OFFER_LEN];
    wire::Appearance {
        arms: if slim { Arms::Slim } else { Arms::Classic },
        pixels: rgba.as_slice().try_into().ok()?,
    }
    .encode_offer(out.as_mut_slice().try_into().ok()?);
    Some(out)
}

#[derive(Default)]
struct Book {
    owner: Option<u128>,
    relay: SkinRelay,
    epochs: BTreeMap<u32, Arc<Epoch>>,
    // Viewer -> skins that were queued to that viewer, with the host's player UUIDs.
    sent: BTreeMap<u32, BTreeMap<u32, (u128, Arc<Epoch>)>>,
}
impl Book {
    fn leave(&mut self, conn: u32) {
        self.relay.leave(conn);
        self.epochs.remove(&conn);
        self.sent.remove(&conn);
        // Other viewers keep the old receipt until they can be sent Clear.
    }
    fn admit_epoch(&mut self, conn: u32, epoch: Arc<Epoch>) -> bool {
        if let Some(old) = self.epochs.get(&conn) {
            if Arc::ptr_eq(old, &epoch) {
                return true;
            }
            self.leave(conn);
            // Other viewers retain their old receipts until they queue a
            // Clear for the old epoch, even if this entity never left view.
        }
        if self.epochs.len() >= MAX_PEERS {
            return false;
        }
        self.epochs.insert(conn, epoch);
        true
    }
}
#[derive(Default)]
struct Shared {
    published: AtomicBool,
    book: Mutex<Book>,
}
#[derive(Clone, Default)]
pub(in crate::game) struct World(Arc<Shared>);
impl World {
    pub(in crate::game) fn publish(&self, owner: u128, account: Option<u128>) {
        let mut b = self.0.book.lock().unwrap_or_else(|e| e.into_inner());
        *b = Book::default();
        b.owner = Some(owner);
        if let Some(offer) = encoded_local_offer(account.filter(|&uuid| uuid == owner)) {
            b.relay.seed_owner(&offer);
        }
        self.0.published.store(true, Ordering::Release);
    }
    pub(in crate::game) fn close(&self) {
        self.0.published.store(false, Ordering::Release);
        *self.0.book.lock().unwrap_or_else(|e| e.into_inner()) = Book::default();
    }
    pub(in crate::game) fn leave(&self, conn: u32) {
        if self.0.published.load(Ordering::Acquire) {
            self.0
                .book
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .leave(conn);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Participation {
    #[default]
    None,
    Owner,
    Discovered,
}
#[derive(Clone)]
pub(in crate::game) struct LocalSprite {
    pub(in crate::game) location: String,
    pub(in crate::game) slim: bool,
    pub(in crate::game) rgba: Arc<[u8]>,
}
#[derive(Default)]
pub(in crate::game) struct Viewer {
    mode: Participation,
    account: Option<u128>,
    epoch: Option<Arc<Epoch>>,
    offered: bool,
    generation: u64,
    sprites: HashMap<u128, LocalSprite>,
}
impl Viewer {
    pub(in crate::game) fn new(
        memory: bool,
        lan: bool,
        realm: bool,
        transferred: bool,
        account: Option<u128>,
    ) -> Self {
        Self {
            account,
            mode: if realm || transferred {
                Participation::None
            } else if memory {
                Participation::Owner
            } else if lan {
                Participation::Discovered
            } else {
                Participation::None
            },
            ..Self::default()
        }
    }
    pub(in crate::game) fn sync(&mut self, transport: &Transport) -> bool {
        if self.mode == Participation::None {
            return false;
        }
        let epoch = play_epoch(transport);
        if !matches!((&self.epoch, &epoch), (Some(a), Some(b)) if Arc::ptr_eq(a,b)) {
            self.sprites.clear();
            self.offered = false;
            self.epoch = epoch;
        }
        self.epoch.is_some()
    }
    pub(in crate::game) fn login(&mut self) {
        self.sprites.clear();
        self.offered = false;
        self.epoch = None;
    }
    /// Pixels for 3D skin layers. Never place a peer's file in the URL/disk downloader.
    pub(in crate::game) fn pixels(&self, location: &str) -> Option<&[u8]> {
        let uuid = u128::from_str_radix(location.rsplit('/').next()?, 16).ok()?;
        self.get(uuid)
            .filter(|s| s.location == location)
            .map(|s| s.rgba.as_ref())
    }
    pub(in crate::game) fn remove(&mut self, uuid: u128) {
        self.sprites.remove(&uuid);
    }
    pub(in crate::game) fn get(&self, uuid: u128) -> Option<&LocalSprite> {
        if self.epoch.as_ref().is_some_and(|e| e.active()) {
            self.sprites.get(&uuid)
        } else {
            None
        }
    }
}

impl Game<'_> {
    pub(in crate::game) fn receive_lan_appearance(&mut self, bytes: &[u8]) {
        let Some(r) = self.remote.as_mut() else {
            return;
        };
        if !r.lan_appearance.sync(r.session.payload_transport()) {
            return;
        }
        let Some(event) = wire::decode_server_appearance(bytes) else {
            return;
        };
        match event {
            ServerAppearance::Request => {
                // The memory owner is seeded directly on publish; a remote/saved server
                // cannot cause a file read or upload, even if it offers this same channel.
                if r.lan_appearance.mode != Participation::Discovered || r.lan_appearance.offered {
                    return;
                }
                let offer = encoded_local_offer(r.lan_appearance.account)
                    .unwrap_or_else(|| wire::VIEW_ONLY.to_vec());
                if self
                    .send_payload_to_server(&PayloadId(wire::CHANNEL.into()), PayloadBytes(offer))
                    .is_ok()
                {
                    if let Some(r) = self.remote.as_mut() {
                        r.lan_appearance.offered = true;
                    }
                }
            }
            ServerAppearance::Clear { server_roster_id } => {
                r.lan_appearance.remove(server_roster_id)
            }
            ServerAppearance::Upsert {
                server_roster_id,
                appearance,
            } => {
                if server_roster_id == r.profile || !r.has_roster_entry(server_roster_id) {
                    return;
                }
                let state = &mut r.lan_appearance;
                if state.sprites.contains_key(&server_roster_id) || state.sprites.len() >= MAX_PEERS
                {
                    return;
                }
                state.generation = state.generation.wrapping_add(1);
                state.sprites.insert(
                    server_roster_id,
                    LocalSprite {
                        location: format!(
                            "meridian/lan_skin/{}/{}/{server_roster_id:032x}",
                            r.session.serial(),
                            state.generation
                        ),
                        slim: appearance.arms == Arms::Slim,
                        rgba: Arc::from(appearance.pixels.as_slice()),
                    },
                );
            }
        }
    }

    pub(in crate::game) fn receive_guest_lan_appearance(&mut self, conn: u32, bytes: &[u8]) {
        let Some(host) = self.lan.as_ref() else {
            return;
        };
        if !host.lan_appearance.0.published.load(Ordering::Acquire) {
            return;
        }
        let Some(g) = host.hub.guest(conn) else {
            return;
        };
        if !g.placed
            || g.disconnect_pending
            || !g.participates_online()
            || g.sender.is_memory_connection()
            || !local_ip(g.address.ip())
        {
            return;
        }
        let Some(epoch) = play_epoch(g.sender.payload_transport()) else {
            return;
        };
        let mut b = host
            .lan_appearance
            .0
            .book
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if b.owner.is_some() && b.epochs.get(&conn).is_some_and(|e| Arc::ptr_eq(e, &epoch)) {
            b.relay.receive(conn, bytes);
        }
    }

    pub(in crate::game) fn flush_lan_appearance(&mut self) {
        if !self
            .lan
            .as_ref()
            .is_some_and(|h| h.lan_appearance.0.published.load(Ordering::Acquire))
        {
            return;
        }
        self.with_lan_lifted(|game, host| game.flush_lan_appearance_world(host));
    }
    fn flush_lan_appearance_world(&mut self, host: &LanHost) {
        let mut b = host
            .lan_appearance
            .0
            .book
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(owner_uuid) = b.owner else { return };
        let mut peers = Vec::new();
        for g in host.hub.guests.iter().filter(|g| {
            host.hub.here(g) && g.placed && !g.disconnect_pending && g.participates_online()
        }) {
            if !g.sender.is_memory_connection() && !local_ip(g.address.ip()) {
                continue;
            }
            let Some(epoch) = play_epoch(g.sender.payload_transport()) else {
                continue;
            };
            if b.admit_epoch(g.conn, epoch) {
                peers.push(g);
            }
        }
        let id = PayloadId(wire::CHANNEL.into());
        let mut budget = BURST;
        for g in &peers {
            if !g.sender.is_memory_connection()
                && b.relay.can_request(g.conn, true)
                && self
                    .queue_current_payload(
                        Endpoint::server(g.sender.clone()),
                        &id,
                        PayloadBytes(wire::REQUEST.to_vec()),
                    )
                    .is_ok()
            {
                b.relay.requested(g.conn);
            }
            // The host never pushes pixels simply because a client negotiated
            // the engine channel: direct/saved/silent clients do not subscribe.
            if !(g.sender.is_memory_connection() && g.uuid == owner_uuid)
                && !b.relay.subscribed(g.conn)
            {
                continue;
            }
            let visible: BTreeSet<_> = peers
                .iter()
                .filter(|other| g.conn != other.conn && g.tracker.is_tracking(other.entity_id))
                .map(|p| p.conn)
                .collect();
            let stale: Vec<_> = b
                .sent
                .get(&g.conn)
                .into_iter()
                .flat_map(|m| m.iter())
                .filter(|(source, (_, old))| {
                    !visible.contains(source)
                        || !b
                            .epochs
                            .get(source)
                            .is_some_and(|now| Arc::ptr_eq(now, old))
                })
                .map(|(&s, (u, _))| (s, *u))
                .collect();
            let mut pending_clear = BTreeSet::new();
            for (source, uuid) in stale {
                if self
                    .queue_current_payload(
                        Endpoint::server(g.sender.clone()),
                        &id,
                        PayloadBytes(wire::encode_clear(uuid).to_vec()),
                    )
                    .is_ok()
                {
                    b.sent.entry(g.conn).or_default().remove(&source);
                } else {
                    pending_clear.insert(uuid);
                }
            }
            for p in &peers {
                if budget == 0 {
                    break;
                }
                if pending_clear.contains(&p.uuid)
                    || !visible.contains(&p.conn)
                    || b.sent.get(&g.conn).is_some_and(|s| s.contains_key(&p.conn))
                {
                    continue;
                }
                let appearance = if p.sender.is_memory_connection() && p.uuid == owner_uuid {
                    b.relay.owner_skin()
                } else {
                    b.relay.guest_skin(p.conn)
                };
                let Some(appearance) = appearance else {
                    continue;
                };
                let mut data = vec![0; wire::UPSERT_LEN];
                wire::encode_upsert(p.uuid, appearance, data.as_mut_slice().try_into().unwrap());
                if self
                    .queue_current_payload(
                        Endpoint::server(g.sender.clone()),
                        &id,
                        PayloadBytes(data),
                    )
                    .is_ok()
                {
                    if let Some(epoch) = b.epochs.get(&p.conn).cloned() {
                        b.sent
                            .entry(g.conn)
                            .or_default()
                            .insert(p.conn, (p.uuid, epoch));
                    }
                    budget -= 1;
                }
            }
        }
    }
}
