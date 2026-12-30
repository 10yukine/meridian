//! LAN-session-only cosmetic state, keyed by the host's live connection handle.
//! No login data, profile mutation, disk storage, or remote lookup is involved.
use horizon_protocol::lan_skin::{self, Appearance, Arms, PIXELS};
use std::collections::BTreeMap;

const MAX_GUESTS: usize = 64;

struct OwnedSkin {
    arms: Arms,
    pixels: Box<[u8; PIXELS]>,
}

impl OwnedSkin {
    fn from_wire(input: &[u8]) -> Option<Self> {
        let skin = lan_skin::decode_offer(input)?;
        // Allocate once, only after exact size and model validation.
        let pixels = Box::<[u8]>::from(skin.pixels.as_slice()).try_into().ok()?;
        Some(Self {
            arms: skin.arms,
            pixels,
        })
    }

    fn appearance(&self) -> Appearance<'_> {
        Appearance {
            arms: self.arms,
            pixels: &self.pixels,
        }
    }
}

enum GuestSlot {
    Requested,
    Viewing,
    Accepted(OwnedSkin),
}

/// Drops with its LAN world. Never shared across world restarts or login sessions.
#[derive(Default)]
pub struct SkinRelay {
    guests: BTreeMap<u32, GuestSlot>,
    owner: Option<OwnedSkin>,
}

impl SkinRelay {
    /// Test before putting Request on the negotiated play connection.
    pub fn can_request(&self, conn: u32, negotiated: bool) -> bool {
        negotiated && self.guests.len() < MAX_GUESTS && !self.guests.contains_key(&conn)
    }

    /// Call only after a request was sent to an eligible, placed guest.
    pub fn requested(&mut self, conn: u32) -> bool {
        if !self.can_request(conn, true) {
            return false;
        }
        self.guests.insert(conn, GuestSlot::Requested);
        true
    }

    /// A sender is the connection already associated with the packet, never payload data.
    pub fn receive(&mut self, sender: u32, offer: &[u8]) -> bool {
        let Some(slot @ GuestSlot::Requested) = self.guests.get_mut(&sender) else {
            return false;
        };
        if offer == lan_skin::VIEW_ONLY {
            *slot = GuestSlot::Viewing;
            return true;
        }
        let Some(appearance) = OwnedSkin::from_wire(offer) else {
            return false;
        };
        *slot = GuestSlot::Accepted(appearance);
        true
    }

    /// Negotiation alone is not participation. The peer must respond to this world's request.
    pub fn subscribed(&self, conn: u32) -> bool {
        matches!(
            self.guests.get(&conn),
            Some(GuestSlot::Viewing | GuestSlot::Accepted(_))
        )
    }

    /// Seed from the local host's chosen appearance, never from a guest packet.
    pub fn seed_owner(&mut self, offer: &[u8]) -> bool {
        if self.owner.is_some() {
            return false;
        }
        self.owner = OwnedSkin::from_wire(offer);
        self.owner.is_some()
    }

    pub fn owner_skin(&self) -> Option<Appearance<'_>> {
        self.owner.as_ref().map(OwnedSkin::appearance)
    }

    pub fn guest_skin(&self, conn: u32) -> Option<Appearance<'_>> {
        match self.guests.get(&conn)? {
            GuestSlot::Requested | GuestSlot::Viewing => None,
            GuestSlot::Accepted(skin) => Some(skin.appearance()),
        }
    }

    /// Returns true if the departed player was visible with a relay skin.
    pub fn leave(&mut self, conn: u32) -> bool {
        matches!(self.guests.remove(&conn), Some(GuestSlot::Accepted(_)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(arms: Arms, color: u8) -> [u8; lan_skin::OFFER_LEN] {
        let mut message = [0; lan_skin::OFFER_LEN];
        Appearance {
            arms,
            pixels: &[color; PIXELS],
        }
        .encode_offer(&mut message);
        message
    }

    #[test]
    fn a_guest_cannot_publish_before_request_or_replace_its_skin() {
        let mut relay = SkinRelay::default();
        let slim = offer(Arms::Slim, 5);
        let classic = offer(Arms::Classic, 19);
        assert!(!relay.can_request(1, false));
        assert!(!relay.receive(1, &slim));
        assert!(relay.can_request(1, true));
        assert!(relay.requested(1));
        assert!(!relay.receive(2, &slim));
        assert!(!relay.receive(1, &slim[..100]));
        assert!(relay.receive(1, &slim));
        assert!(!relay.receive(1, &classic));
        assert_eq!(relay.guest_skin(1).unwrap().arms, Arms::Slim);
        assert_eq!(relay.guest_skin(1).unwrap().pixels[0], 5);
    }

    #[test]
    fn viewing_needs_a_requested_opt_in_and_never_implies_an_offer() {
        let mut r = SkinRelay::default();
        assert!(!r.receive(7, &lan_skin::VIEW_ONLY));
        assert!(r.requested(7));
        assert!(!r.subscribed(7));
        assert!(r.receive(7, &lan_skin::VIEW_ONLY));
        assert!(r.subscribed(7));
        assert!(r.guest_skin(7).is_none());
        assert!(!r.receive(7, &offer(Arms::Slim, 12)));
        assert!(!r.leave(7));
        assert!(!r.subscribed(7));
    }
    #[test]
    fn disconnect_frees_the_slot_and_owner_is_separate() {
        let mut relay = SkinRelay::default();
        assert!(relay.seed_owner(&offer(Arms::Classic, 31)));
        assert!(!relay.seed_owner(&offer(Arms::Slim, 97)));
        for i in 0..MAX_GUESTS as u32 {
            assert!(relay.requested(i));
        }
        assert!(!relay.requested(MAX_GUESTS as u32));
        assert!(relay.receive(0, &offer(Arms::Slim, 32)));
        assert!(relay.leave(0));
        assert!(relay.guest_skin(0).is_none());
        assert!(!relay.receive(0, &offer(Arms::Slim, 34)));
        assert!(relay.requested(0));
        assert_eq!(relay.owner_skin().unwrap().pixels[0], 31);
    }
}
