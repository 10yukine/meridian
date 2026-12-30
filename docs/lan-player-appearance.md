# Local Meridian player skins

An offline-name host opens a world with **Open to LAN**. A second Meridian player on the same network picks that world from the LAN discovery list. With the optional `meridian:lan_skin` play channel on both sides, each player can see the other player's locally selected skin and Classic/Slim arm model. No skin service or internet connection is part of this exchange.

- The local host's skin is read in process on successful publication. A guest offers its 64×64 RGBA appearance only in response to the published host's request. An offer contains no account name, UUID, URL, file path or credentials. The host obtains the sender's player ID from its own connection roster.
- The server sends skin bytes only to an opted-in viewer tracking that player. It waits for a live response to its request; a viewer with no cached local skin can reply without uploading a file. Both ends require a local-scope IP (private/link-local/loopback); a public address, including a port-forwarded public server, does not opt in. New viewers receive the current appearance; a disconnect, change of play epoch, or loss of tracking clears the old view. Peer cosmetics are RAM-only and do not populate authenticated texture properties, the item/object profile cache, or the skin download cache.
- A locally signed-in player may offer their **worn, previously cached** launcher slot to a discovered offline-mode host. If the slot is not cached, no file is shared. Signed textures and login policy are unchanged: a server that requires an authenticated online login still requires one. An offline-name host is the supported way to test two offline names.
- Vanilla peers remain compatible. Selecting a saved connection, direct connect, Realms, joining via server transfer or opening a replay does not opt that client into LAN skin sharing. This is not a public skin registry or support for arbitrary remote servers.
- The visible fallback is for live players and their player-list/spectator heads, not entity identity, capes, NPC textures or transfer of imported mods.

## Physical acceptance check (signed combined APK)

1. Give two distinct offline-name accounts noticeably different skins; set one to Classic and one to Slim. Put both phones on the same Wi-Fi with no internet and use the same signed APK.
2. Host on one phone, open the world to LAN, then select the discovered server on the other phone. With both players near each other, check both third-person bodies, arms and heads; save a screenshot from each phone.
3. Leave on the guest, change its skin and arm model, rejoin through discovery and verify the owner sees the new design. Walk out of tracking range and back.
4. If an already signed-in test account with an already-cached worn slot is available, join the same offline-name host and verify both directions. No fresh sign-in or account changes are required for the two-offline-player test.
5. A vanilla guest or an older Meridian build must still be able to join under the world's existing login rules. No offline skin should be promised on that guest.

A localhost handler test is not a two-phone world/render test; keep those results separate.
