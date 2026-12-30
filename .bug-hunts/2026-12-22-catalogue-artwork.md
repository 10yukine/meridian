# Catalogue artwork parity (Build 31, A14)

Observed: Global Search `fresh` renders initials despite Discover showing Fresh Animations artwork; Mods shelves show initials despite an official icon. Expected: the same catalogue project has the same available artwork on every launcher surface, with fallback only when art is unavailable.

Exact base: f846d81ecaac4aa501a1ea7749f5a21fa51fa77d. Parent reproduced on signed A14 code 31. Static failing check: `draw_browse` must resolve catalogue hits before falling back; current branch uses unconditional `home::monogram` for non-profile results. Native compilation is deferred to Colab.

| Hypothesis | Falsified if | Observed | Verdict |
|---|---|---|---|
| Search provider omitted art | Home can display same project | Home displays Fresh Animations; same discovery result is used by Search | Falsified |
| Registry icons missing | Published index has an icon and responds | 46/46 mods publish icon; four affected assets return HTTP 200 | Falsified |
| UI drops metadata/art | Search resolves cache and Mods preserves icon | Search unconditionally renders initials; Home excludes Mods; backend copies no icon metadata | Survived |

Resolution: typed (provider, stable project ID) keys; one launcher catalogue art painter, a bounded cache and shared demand-based queue, and validated full-index registry mod icon lookup. Existing installed pack metadata/archive fallback and owner-specific UI mutations remain unchanged; installed registry mods are eligible by exact ID, local/builtin mods are not. No profile-data writes, native build or phone changes.

Validation: original static regression check fails at base and passes now. Rustfmt parsed all 13 modified Rust files. Standalone rustc harness (extracted exact key/queue/owner logic with decode/network stubs, not a Meridian build) passed 4/4: typed/invalid art, duplicate names and request deduplication, cache bounds, local/builtin isolation. Native integration tests additionally cover renderer resolver across provider-order changes, transparent PNG rejection, and canonical icon independence from query; they require Colab compilation. On-device A14 evidence still required for visible artwork, cold cache, all Home genre shelves, Global Search, Add, Album and Find.
