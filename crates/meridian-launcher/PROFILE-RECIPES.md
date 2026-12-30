# Profile recipe v1

A recipe describes a new profile, not a backup of the sender's installation.
The Android flow and the App Links filter are staged, not enabled or published.

**Current contract:** `Backend::export_profile_recipe(id)` projects display name, profile kind,
this build's exact Minecraft version and Logical Zoom on/off. Its serialized form is a tagged,
strict JSON record of at most 512 bytes. A string of arbitrary mod IDs, a manifest URL or a file
attachment is not a recipe. `ProfileRecipe::decode` is pure and never downloads or writes.
A caller should display those settings and clarify that custom content is excluded. Only after
the recipient approves should it create and run the backend profile recipe copy job, off the UI thread.
The hidden Meridian Bedrock HUD stays enabled; neither its state nor its binary comes from a sender.

The real backend uses the recipient's locally bundled packages only, checks their expected
manifest IDs, writes into a new private profile directory, then publishes its local library entry.
It never overwrites an instance, changes the selected profile, marks game files downloaded or
starts Minecraft. With a name collision the new display name gets a numeric suffix. A named
Vanilla copy remains Vanilla; the built-in default is never overwritten. The copy uses its own
default artwork. No account, token, paths, save data, custom art/mods/configs, packs, shaders,
runtime binaries, game assets or mod archives are sent.

The recipe in the URL is visible to its recipients and cannot be revoked. No upload,
database, or link-generation service is involved. If the app is absent, the website should
ask the recipient to reopen the original link after installation. A link preview or crawler
never imports anything. A hosted opaque ID would be necessary for expiry or revocation.

## Staged Android transport

Canonical v1 link: https://playmeridian.dev/share/p/<unpadded-base64url-of-canonical-JSON>.
The schema and order are schema, game, name, kind, logical_zoom; inbound URLs must match
the canonical bytes exactly and use the launcher's Minecraft version. Copy Link writes
only the URL. Facebook gets the bare URL to build its card from the hosted page. Discord and More
get a short caption and the URL. Android's chooser is used if a requested app is absent;
no recipients are selected and nothing is posted from Meridian. Share image instead
explicitly opens the system chooser for the separate rendered PNG; it doesn't send an
archive, mods, or any source files. The website controls its generic link
art. Profile posters are never uploaded. Builds with `MERIDIAN_COVER_UPLOAD_ENABLED=1` upload a small
copy of the profile's cover for the link's preview, a photo the player picked included; the share
sheet says so for such a photo.

By default the old image share actions remain active, and Android has no app-link intent
filter. Activation requires all of the following in a later, signed production build:
verify the public HTTPS link and generic preview asset, host /.well-known/assetlinks.json
for the production package and signing certificate, compile the regular ARM64 Android library with MERIDIAN_RELEASE=1 and
MERIDIAN_PROFILE_LINKS_VERIFIED=1 (do not enable offline-qa). Pass the same link opt-in,
-Release, -VersionCode and -VersionName to packaging/android/Build-Apk.ps1. With a
precompiled libmeridian.so, pass -LibraryPath and a separate -OutputDirectory. The
packager requires its defined meridian_profile_links_build_v1 dynamic export and appends
packaging/android/ProfileLinks.intent-filter.xml only to the production MeridianActivity.
Without that opt-in, it rejects a marked native library and emits no App Links filter.
Then verify Android domain association, fresh-copy
consent, and target/fallback behavior on signed hardware. Do not activate in Offline QA.
Opening a browser link alone cannot modify the app.
