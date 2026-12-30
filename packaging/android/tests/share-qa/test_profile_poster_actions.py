"""Source-only audit. Run with Python; does not build, install or contact a device."""
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
def read(path):
    return (ROOT / path).read_text(encoding="utf-8")

JAVA_DIR = "packaging/android/java/io/github/u10yukine/meridian/"
SHEET = read("crates/horizon-client/src/mobile_launcher/phone_share.rs")
HOST = read("crates/horizon-client/src/game/runtime/mobile_launcher_host.rs")
JAVA = read(JAVA_DIR + "MeridianActivity.java")
BRIDGE = read("crates/meridian-android/src/activity.rs")
PROVIDER = read(JAVA_DIR + "ProfileCardProvider.java")
CACHE = read(JAVA_DIR + "ShareCardStore.java")

class Contract(unittest.TestCase):
    def test_distinct_destinations(self):
        for item, code in [("CopyImage", 2), ("Discord", 1), ("More", 0), ("Facebook", 3), ("Messenger", 5)]:
            self.assertIn(f"Command::{item}", SHEET)
            self.assertIn(f"D::{item} => {code}", HOST)
        self.assertIn("destination == 2", JAVA)
        self.assertIn("destination == 1", JAVA)
        poster_route = JAVA.split("private void openProfileCardShare(", 1)[1].split("\n    }", 1)[0]
        self.assertIn("Intent.createChooser(send, null)", poster_route)
        self.assertLess(poster_route.index(".setPackage(preferred)"), poster_route.index("Intent.createChooser(send, null)"))
        for token in ["Intent.EXTRA_STREAM", "Intent.EXTRA_TEXT", "FLAG_GRANT_READ_URI_PERMISSION",
                      "com.facebook.katana", "com.discord", 'setType("image/png")']:
            self.assertIn(token, poster_route)
        self.assertIn("p.facebook_share_badge(", SHEET)
        self.assertNotIn("draw_facebook_mark(", SHEET)

    def test_bundled_badge_and_no_persistent_disclosures(self):
        theme = read("crates/horizon-client/src/ui_theme.rs")
        asset = ROOT / "crates/horizon-client/src/mobile_launcher/art/facebook-share.rgba"
        data = asset.read_bytes()
        self.assertEqual(len(data), 96 * 96 * 4)
        self.assertEqual(data[3], 0)
        self.assertIn(bytes((8, 102, 255, 255)), data)
        self.assertIn(bytes((255, 255, 255, 255)), data)
        self.assertIn('include_bytes!("mobile_launcher/art/facebook-share.rgba")', theme)
        self.assertIn("Key::FacebookShareBadge", theme)
        for notice in ["The link includes", "If an app drops the link", "Imported files aren", "notice_h"]:
            self.assertNotIn(notice, SHEET)

    def test_no_standalone_image_buttons(self):
        for removed in ("Command::SaveImage", "Command::ShareImage", "let image_actions"):
            self.assertNotIn(removed, SHEET)

    def test_jni_submission_and_completion(self):
        self.assertIn('"shareProfileCard", "([BLjava/lang/String;Ljava/lang/String;IJ)Z"', BRIDGE)
        self.assertIn('"profileCardStatus", "(JZ)I"', BRIDGE)
        self.assertIn("boolean shareProfileCard(final byte[] png, final String url, final String caption,", JAVA)
        self.assertIn("int profileCardStatus(long ticket, boolean cancel)", JAVA)
        self.assertIn("self.screen.finish_card_share(ticket, -1)", HOST)
        self.assertIn("self.screen.pending_share_ticket() != Some(ticket)", HOST)
        self.assertIn("self.screen.finish_card_share(ticket, result)", HOST)

    def test_silent_abort_removed(self):
        start = JAVA.index("if (isFinishing() || isDestroyed() || !hasWindowFocus()")
        self.assertLess(JAVA.index("cardResult = 3;", start), JAVA.index("return;", start))
        for mode in ["cardResult = 1;", "cardResult = 2;", "cardResult = clipboard ? 6 : 5", "failCard(ticket, 4)"]:
            self.assertIn(mode, JAVA)
        self.assertIn("generation != focusGeneration.get()", JAVA)
        self.assertIn("if (!hasFocus) focusGeneration.incrementAndGet();", JAVA)
        self.assertNotIn("openProfileCardShare(", JAVA[JAVA.index("void onWindowFocusChanged("):])
        self.assertIn("Sharing interrupted. Tap again to retry.", SHEET)
        self.assertIn("session.pending.get() != Some(ticket)", SHEET)
        self.assertIn("session.pending.get().is_some() { return None; }", SHEET)

    def test_clipboard_scope(self):
        self.assertIn("setPrimaryClip(ClipData.newUri(getContentResolver()", JAVA)
        self.assertNotIn("grantUriPermission(", JAVA[JAVA.index("boolean shareProfileCard("):JAVA.index("public boolean pickSkin()")])
        self.assertIn('builder.appendPath("clipboard")', PROVIDER)
        self.assertIn('"r".equals(mode)', PROVIDER)
        self.assertIn("seg.size() == 2", PROVIDER)
        self.assertIn("if (!clipboard && seg.size() != 1)", PROVIDER)
        self.assertIn("clipboard ? 2 : MAX_FILES", CACHE)
        self.assertIn("TTL_MS", CACHE)
        self.assertIn('clipboard ? "meridian-clipboard-cards" : "meridian-share-cards"', CACHE)
        self.assertIn('if cfg!(feature = "offline-qa") => session', SHEET)

    def test_link_uses_text_without_access_to_profile_files(self):
        route = JAVA.split("public boolean shareProfileLink(", 1)[1].split("\n    }", 1)[0]
        for text in ['Intent.ACTION_SEND', '.setType("text/plain")', ".putExtra(Intent.EXTRA_TEXT, text)",
                     '"com.facebook.katana"', '"com.discord"', "Intent.createChooser(send, null)",
                     'ClipData.newPlainText("Meridian profile link", text)']:
            self.assertIn(text, route)
        for attachment in ["EXTRA_STREAM", "ShareCardStore", "FLAG_GRANT_READ_URI_PERMISSION"]:
            self.assertNotIn(attachment, route)
        self.assertLess(route.index("startActivity(new Intent(send).setPackage(preferred))"),
                        route.index("Intent.createChooser(send, null)"))
        manifest = read("packaging/android/AndroidManifest.xml")
        self.assertNotIn('android:host="playmeridian.dev"', manifest)

    def test_link_actions_and_responsive_lanes(self):
        self.assertIn("Command::CopyLink, Command::Facebook, Command::Messenger, Command::Discord, Command::More", SHEET)
        self.assertIn("((w / lane_min) as usize).max(1)", SHEET)
        self.assertIn("circle.min((lane - 4.).max(1.))", SHEET)
        self.assertIn("matches!(cmd, Command::Facebook | Command::Discord | Command::Messenger | Command::More)", SHEET)
        self.assertIn("destination: 2", SHEET)
        self.assertIn("p.share_poster(", SHEET)
        self.assertIn('let selector_h = if show_styles { 51. } else { 0. };', SHEET)
        for count in (4, 5):
            for width in (180, 239, 240, 260, 285, 298, 309, 320, 384, 411, 416):
                circle = 44 if width < 285 else 58
                cols = min(count, max(1, width // (circle + 4)))
                lane = min(88, width / cols)
                self.assertGreaterEqual(lane - 4, circle)
                for first in range(0, count, cols):
                    row = min(cols, count - first)
                    centers = [width / 2 + (i + .5 - row / 2) * lane for i in range(row)]
                    self.assertGreaterEqual(centers[0] - lane / 2, -.001)
                    self.assertLessEqual(centers[-1] + lane / 2, width + .001)
                    self.assertGreaterEqual(lane, 48)

    def test_messenger_uses_existing_read_only_artwork_handoff(self):
        method = JAVA.split("private void openProfileCardShare", 1)[1].split("    private ", 1)[0]
        self.assertIn('destination == 5 ? "com.facebook.orca"', method)
        self.assertIn('Messenger unavailable. Choose another app.', method)
        self.assertIn('Intent.EXTRA_STREAM, uri', method)
        self.assertIn('Intent.EXTRA_TEXT, text', method)
        self.assertIn('FLAG_GRANT_READ_URI_PERMISSION', method)
        self.assertNotIn('FLAG_GRANT_WRITE_URI_PERMISSION', method)
        self.assertLess(method.index("new Intent(send).setPackage(preferred)"),
                        method.index("Intent.createChooser(send, null)"))

    def test_optional_upload_is_action_gated_and_canonical_fallback_survives(self):
        wrapper = SHEET.split("fn share_with_cover(", 1)[1].split("pub(super) fn share_command", 1)[0]
        self.assertIn('option_env!("MERIDIAN_COVER_UPLOAD_ENABLED") == Some("1")', wrapper)
        self.assertIn('!cfg!(any(test, feature = "offline-qa"))', wrapper)
        self.assertIn("links_enabled()", wrapper)
        self.assertIn("ShareProfileCard { link: Some(_), .. }", wrapper)
        self.assertIn("action\n    }", wrapper)
        self.assertEqual(SHEET.count("self.share_with_cover("), 2)
        self.assertNotIn("share_with_cover", SHEET.split("pub(super) fn draw_share_sheet(", 1)[1])
        self.assertIn("if self.screen.pending_share_ticket() == Some(ticket)", HOST)
        self.assertIn("self.handle_launcher_action(Some(*prior), event_loop)", HOST)
        self.assertIn("ProfileLinkPolicy.validOutgoingUrl(url)", JAVA)
        self.assertIn("destination > 5", JAVA)
        filter_xml = read("packaging/android/ProfileLinks.intent-filter.xml")
        self.assertIn('android:pathPrefix="/share/p/"', filter_xml)
        self.assertNotIn("/share/c/", filter_xml)

    def test_footer_geometry(self):
        # These assertions couple measurements to the actual source constants.
        for token in ["0., 390.", "w * 0.54 * 16. / 9.", "44. } else { 58.", "8. } else { 16.",
                      "(w / cols as f32).min(88.)", "let footer = selector_y + selector_h",
                      "action_h + note_h"]:
            self.assertIn(token, SHEET)
        for width, available in [(180, 240), (260, 560), (285, 355), (298, 387), (320, 655),
                                 (384, 790), (411, 850), (416, 900), (320, 255)]:
            for count in (4, 5):
                for has_note in (False, True):
                    compact = available < 355 or width < 285
                    circle, gap = (44, 8) if compact else (58, 16)
                    cols = min(count, max(1, width // (circle + 4)))
                    row_h = gap + circle + 33
                    action = row_h * ((count + cols - 1) // cols)
                    note = 21 if has_note else 0
                    selector = 51 if (count == 4 or available >= 387) and available >= 24 + 8 + 51 + action + note else 0
                    trailing = 8 + selector + action + note
                    poster = min(max(0, min(390, available - 24 - trailing)), width * .54 * 16/9)
                    top = max(available - 24 - poster - trailing, 0)
                    footer = top + 24 + poster + 8 + selector
                    self.assertGreaterEqual(top, 0)
                    self.assertLessEqual(footer + action + note, available + .001)
                    if width >= 411 and available > 600:
                        self.assertAlmostEqual(poster, 390)
                        self.assertAlmostEqual(poster * 9 / 16, 219.375)

if __name__ == "__main__":
    unittest.main()
