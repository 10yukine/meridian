//! Optional LAN cosmetics. These packets never carry account properties or establish identity.
//! The host must request an offer before a guest shares a chosen skin.
pub const CHANNEL: &str = "meridian:lan_skin";
pub const VERSION: &str = "2";
pub const REQUEST: [u8; 1] = [2];
/// Guest explicitly wants to see peers but has no local appearance to share.
pub const VIEW_ONLY: [u8; 1] = [3];
pub const PIXELS: usize = 64 * 64 * 4;
pub const OFFER_LEN: usize = 1 + PIXELS;
const EVENT_HEADER: usize = 1 + 16;
pub const UPSERT_LEN: usize = EVENT_HEADER + OFFER_LEN;
pub const CLEAR_LEN: usize = EVENT_HEADER;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Arms {
    Classic,
    Slim,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Appearance<'a> {
    pub arms: Arms,
    pub pixels: &'a [u8; PIXELS],
}

impl Appearance<'_> {
    /// An offer has no target. The LAN host identifies the offering connection.
    pub fn encode_offer(self, out: &mut [u8; OFFER_LEN]) {
        out[0] = match self.arms {
            Arms::Classic => 0,
            Arms::Slim => 1,
        };
        out[1..].copy_from_slice(self.pixels);
    }
}
pub fn decode_offer(input: &[u8]) -> Option<Appearance<'_>> {
    let [model, pixels @ ..] = input else {
        return None;
    };
    let arms = match model {
        0 => Arms::Classic,
        1 => Arms::Slim,
        _ => return None,
    };
    Some(Appearance {
        arms,
        pixels: pixels.try_into().ok()?,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerAppearance<'a> {
    Request,
    Upsert {
        server_roster_id: u128,
        appearance: Appearance<'a>,
    },
    Clear {
        server_roster_id: u128,
    },
}

pub fn decode_server_appearance(input: &[u8]) -> Option<ServerAppearance<'_>> {
    // A client consumes these only after optional negotiation and only for its
    // already-known game roster; never add a player or alter identity from a skin.
    if input == REQUEST {
        return Some(ServerAppearance::Request);
    }
    let (head, body) = input.split_at_checked(EVENT_HEADER)?;
    let server_roster_id = u128::from_be_bytes(head[1..].try_into().ok()?);
    match head[0] {
        0 if body.is_empty() => Some(ServerAppearance::Clear { server_roster_id }),
        1 => Some(ServerAppearance::Upsert {
            server_roster_id,
            appearance: decode_offer(body)?,
        }),
        _ => None,
    }
}
pub fn encode_upsert(server_roster_id: u128, a: Appearance<'_>, out: &mut [u8; UPSERT_LEN]) {
    out[0] = 1;
    out[1..EVENT_HEADER].copy_from_slice(&server_roster_id.to_be_bytes());
    a.encode_offer((&mut out[EVENT_HEADER..]).try_into().unwrap());
}
pub fn encode_clear(server_roster_id: u128) -> [u8; CLEAR_LEN] {
    let mut bytes = [0; CLEAR_LEN];
    bytes[1..].copy_from_slice(&server_roster_id.to_be_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_models_round_trip_without_a_client_chosen_target() {
        for arms in [Arms::Classic, Arms::Slim] {
            let p = [17; PIXELS];
            let a = Appearance { arms, pixels: &p };
            let mut offer = [0; OFFER_LEN];
            a.encode_offer(&mut offer);
            assert_eq!(decode_offer(&offer), Some(a));
            assert_eq!(offer[1..], p);
            let id = 0xfedc_0000_002a;
            let mut update = [0; UPSERT_LEN];
            encode_upsert(id, a, &mut update);
            assert_eq!(
                decode_server_appearance(&update),
                Some(ServerAppearance::Upsert {
                    server_roster_id: id,
                    appearance: a,
                })
            );
            assert_eq!(decode_offer(&update), None);
        }
    }
    #[test]
    fn strict_messages_and_removal() {
        assert_eq!(
            decode_server_appearance(&REQUEST),
            Some(ServerAppearance::Request)
        );
        assert!(decode_offer(&REQUEST).is_none());
        assert!(decode_server_appearance(&[REQUEST[0], 0]).is_none());
        let clear = encode_clear(99);
        assert_eq!(
            decode_server_appearance(&clear),
            Some(ServerAppearance::Clear {
                server_roster_id: 99
            })
        );
        assert_eq!(decode_server_appearance(&clear[..CLEAR_LEN - 1]), None);
        let mut invalid = [2; OFFER_LEN];
        assert!(decode_offer(&invalid).is_none());
        invalid[0] = 1;
        assert!(decode_offer(&invalid[..OFFER_LEN - 1]).is_none());
        let mut update = [0; UPSERT_LEN];
        update[0] = 0;
        assert!(decode_server_appearance(&update).is_none());
        update[0] = 2;
        assert!(decode_server_appearance(&update).is_none());
    }
}
