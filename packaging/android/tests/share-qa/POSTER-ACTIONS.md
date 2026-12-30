# Profile poster action regression cases

This is a source-only candidate based on private build 11. The layout test inspects source constants; it is not a screenshot or evidence of a live Android handoff.

On an authorized test device, use a disposable profile and a **local test consumer**. Do not choose a real recipient or send a message.

- Open Share from profile details and from first-time preparation. Tap each of the four styles. Copy image should preserve the selected PNG, with no chooser, and an independent consumer supporting image pastes should read identical dimensions and pixels through its temporary clipboard URI. Test paste after switching apps and after repeated More actions. Some apps accept text only; distinguish that limitation from an invalid URI. Clipboard images are temporary, subject to system cache/clipboard clearing and a 24-hour provider expiry.
- More must open the Android chooser. Cancel once, return to the same preview/style, then use the test receiver and decode the PNG to confirm exact URI-read access; opening a chooser is not proof of transfer.
- With Discord installed, a direct tap should open its composer only. Cancel without sending. Without a compatible Discord activity, confirm fallback to the unscoped chooser. If neither opens, stay on the same preview and show a localized error; an explicit new tap retries.
- Interrupt foreground focus while PNG preparation is pending. On returning, ensure the sheet presents a retry, never launches an external app by itself, and never copies in the background. Close the sheet during pending work and reopen another profile to check stale results do not attach to the new preview.
- Capture the open share sheets at the same viewport as the A32/A14 refs. Compare grip-to-preview, 9:16 preview, swatches, divider gap and three bottom-action hit boxes. Recheck with large text, long translations, system insets, animation disabled, and imported-file warning visible. Offline QA must suppress all platform actions.

## Verified-link sheet

- Copy link must put exactly the canonical URL on the clipboard, not the caption, the PNG or a URI grant.
- Verify the visible 9:16 preview matches the exported PNG. In portrait and compact splash-sheet viewports, check the artwork, Save image, Share image, four primary targets and all hit boxes fit without overlaps.
- Tap Save image; cancel Android Files once, then select a disposable local destination. Decode the saved PNG and compare it with the transfer fixture; no photo or storage permission dialog should appear. No file is written by Meridian on cancellation.
- On a local chooser test receiver, verify More carries both the exact PNG bytes and the canonical URL/caption together. Share image should hand over only the PNG. Using installed official Facebook and Discord composers, verify both receive the stream request, without choosing a recipient or posting. Confirm the same extras reach the generic chooser if a target is unavailable. If a social app omits the text in its composer, Copy link remains the explicit, non-destructive fallback.
