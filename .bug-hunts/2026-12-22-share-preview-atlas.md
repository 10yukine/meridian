# Build31 A14 share preview under atlas pressure

Observed: 21-share-default and 22-share-gradient show a grey arrow instead of the bundled Facebook logo after catalog browsing. 30 and 34 show the correct logo but a visibly low-resolution preview; 35 confirms sharp full-size export.

Diagnosis: ui_theme.rs allocates shared glyph/catalog/poster pixels from one shelf. The preview progressively downsizes and permanently reuses its first fitting slot; the badge tries one allocation and falls back to a generic arrow. Both can degrade independently under shelf pressure.

Regression: saturate the launcher shelf, render two different poster serials and Facebook, verify both full-size patches land in separate fixed regions without moving the shared shelf or asking for a recycle. Change style and repeat; assert the latest full-size contents overwrite only the poster slot. Existing boot atlas fallback remains covered. Device test remains for Build32 after cloud compilation.
