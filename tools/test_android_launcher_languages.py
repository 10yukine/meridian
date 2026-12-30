#!/usr/bin/env python3
"""Build-free Android locale contract checks. No SDK, network, device or account access."""
from pathlib import Path
import hashlib,json,re,unittest
import android_launcher_languages as cat

ROOT=cat.ROOT
def source(path): return (ROOT/path).read_text(encoding="utf8")
class AndroidLanguages(unittest.TestCase):
    def test_exact_coverage_and_assets(self):
        enum=source("crates/meridian-launcher/src/i18n.rs").split("/// Where downloading")[0]
        locales=dict((v,k) for k,v in re.findall(r'#\[serde\(rename = "([^"]+)"\)\]\s+([A-Za-z]+),',enum))
        arms=source("crates/meridian-launcher/src/android_language_tables.rs")
        m=re.findall(r'Language::(\w+) => include_bytes!\("\.\./assets/android-lang/([^"]+).json"\)',arms)
        self.assertEqual(len(m),86)
        self.assertEqual(dict(m),{v:k for v,k in locales.items() if k!="en"})
        self.assertEqual({x.stem for x in cat.OUT.glob("*.json")},set(dict(m).values()))
        for code in dict(m).values():
            data=cat.read(cat.OUT/f"{code}.json")
            self.assertLess((cat.OUT/f"{code}.json").stat().st_size,1<<20)
            self.assertTrue(data)
            for k,v in data.items(): self.assertTrue(cat.good(k,v),(code,k))
            for k in ["Welcome to Meridian","Continue with Microsoft","Continue with Ely.by","Play offline",
                      "Home","Search","Profiles","Skins","Settings","Language","Files","Share"]:
                self.assertIn(k,data,(code,k))
    def test_supplement_and_authored_provenance(self):
        codes={e["code"] for e in cat.read(cat.ASSETS/"launcher-languages.json")["files"]}
        paths=list((cat.OVERRIDES/"supplement").glob("*.json"))
        self.assertEqual({p.stem for p in paths},codes)
        self.assertEqual(len(paths),86)
        fixed=set(cat.read(cat.OVERRIDES/"supplement/fil.json"))
        self.assertEqual(len(fixed),15)
        for p in paths:
            vals=cat.read(p);self.assertEqual(set(vals),fixed)
            for k,v in vals.items():
                self.assertTrue(cat.good(k,v));self.assertEqual(re.findall(r"\d+",k),re.findall(r"\d+",v))
        inventory=cat.source_keys()
        for p in (cat.OVERRIDES/"authored").glob("*.json"):
            self.assertIn(p.stem,codes)
            vals=cat.read(p);self.assertFalse(set(vals)-inventory)
            for k,v in vals.items():
                self.assertTrue(cat.good(k,v))
                source_numbers=sorted(re.findall(r"\d+",k)); localized_numbers=sorted(re.findall(r"\d+",v))
                # Japanese/Chinese convention: the English spelled-out "one-block" often becomes 1.
                if k=="Automatically jumps over one-block ledges while walking." and localized_numbers==["1"]: continue
                self.assertEqual(source_numbers,localized_numbers,(p.stem,k))
    def test_playtime_estimate_and_placeholder(self):
        for path in cat.OUT.glob("*.json"):
            table=cat.read(path)
            self.assertTrue(cat.good("No playtime recorded",table.get("No playtime recorded")))
            self.assertTrue(cat.good("Estimating…",table.get("Estimating…")))
            self.assertTrue(cat.good("Playtime: {time}",table.get("Playtime: {time}")))
    def test_share_strings_all_languages(self):
        keys={"Imported files aren’t included","Imported mod","Not shared","Copy image","Image copied","Sharing interrupted. Tap again to retry.","Tap again to retry",
              "Could not copy image","Preparing image…","Couldn't open the share sheet",
              "Could not prepare the share image.","System sharing is disabled in Offline QA."}
        for p in cat.OUT.glob("*.json"):
            table=cat.read(p)
            for k in keys:
                self.assertTrue(cat.good(k,table.get(k)),(p.stem,k))
    def test_filipino_all_inventoried_templates(self):
        self.assertEqual(cat.source_keys()-cat.read(cat.OUT/"fil.json").keys(),set())
        for k,v in {"Welcome to Meridian":"Maligayang pagdating sa Meridian","Profiles":"Mga profile","Share":"Ibahagi"}.items():
            self.assertEqual(cat.read(cat.OUT/"fil.json")[k],v)
    def test_signin_and_both_settings_reach_backend(self):
        auth=source("crates/horizon-client/src/mobile_launcher/auth.rs")
        self.assertIn('tr("Continue with Microsoft")',auth)
        self.assertIn('tr("Welcome to Meridian")',auth)
        for f in ('login_settings.rs','phone_settings_section.rs'):
            s=source("crates/horizon-client/src/mobile_launcher/"+f)
            self.assertIn("ButtonId::ToggleLanguagePicker",s)
            self.assertIn('tr("Language")',s)
        s=source("crates/horizon-client/src/mobile_launcher/mod.rs")
        self.assertRegex(s,r"self\.backend\.set_language\(lang\);\s*self\.sync_language\(\)")
        real=source("crates/meridian-launcher/src/real.rs")
        self.assertIn("load_for_launcher(&root, saved_lang)",real)
        a=real.split("fn set_language(&mut self, language: Language) {",1)[1].split('#[cfg(not(target_os = "android"))]',1)[0]
        self.assertLess(a.index("load_for_launcher"),a.index("save_language"))
        self.assertLess(a.index("save_language"),a.index("i18n::set(language)"))
        self.assertNotIn("fetch",a)
    def test_android_shaper_registered_before_screen(self):
        s=source("crates/meridian-android/src/lib.rs")
        self.assertLess(s.index("launcher_text::register"),s.index("horizon_client::game::mobile_launcher_host::run(&home)"))
        rust=source("crates/meridian-android/src/activity.rs")
        self.assertIn('"(Ljava/lang/String;Ljava/lang/String;IIZ)[I"',rust)
        self.assertIn('env.with_local_frame(6',rust)
        java=source("packaging/android/java/io/github/u10yukine/meridian/MeridianActivity.java")
        self.assertIn("int[] shapeLauncherText(String text, String lang, int quarterPx, int face, boolean paintPixels)",java)
        self.assertIn("android.text.StaticLayout.Builder.obtain",java)
        self.assertIn("paint.setTextLocale(locale)",java)
        self.assertIn("layout.draw(c)",java)
        theme=source("crates/horizon-client/src/ui_theme.rs")
        self.assertIn("use_pixel_pack_for_line(atlas, text)",theme)
        self.assertIn("use_pixel_pack_for_line(self.atlas, text)",theme)
        self.assertIn("unformatted(text).any(contextual_script)",theme)
        self.assertIn("has_visible_default_glyph(ch)",theme)
        self.assertIn("width * height",rust)
        self.assertIn("layout.getLineBaseline(0)",java)
        # The ticketed bridge is the only combined Android contract; clipboard and
        # activity results are surfaced by the translated Rust sheet, not Java toasts.
        self.assertIn('"([BIJ)Z"',rust)
        self.assertIn('"(JZ)I"',rust)
        self.assertRegex(java,r"boolean\s+shareProfileCard\(final byte\[\] png,\s*final int destination,\s*final long ticket\)")
        self.assertRegex(java,r"int\s+profileCardStatus\(long ticket,\s*boolean cancel\)")
        self.assertNotIn("([BZLjava/lang/String;Ljava/lang/String;)Z",rust)
        self.assertNotIn("final String openError, final String imageError)",java)
        self.assertIn("BootstrapPixelGlyph",theme)
        self.assertIn("PlatformLine",theme)
        self.assertIn("launcher_text::register(activity::launcher_text)",s)
        self.assertNotIn('Intent.createChooser(send, "Share profile")',java)
        poster=source("crates/horizon-client/src/mobile_launcher/profile_poster.rs")
        self.assertIn("base - mask.baseline",poster)
        self.assertIn("system::shape(&logical, locale, q, face, true)",poster)
        # The app can choose a non-Geist language without a prepared Minecraft resource atlas.
        for f in ("mod.rs","settings.rs","login_settings.rs","phone_settings_section.rs"):
            self.assertIn("ui_theme::system_launcher_text() || lang.bundled_font_supported()",source("crates/horizon-client/src/mobile_launcher/"+f))
    def test_pinned_originals_not_replaced(self):
        manifest=cat.read(cat.ASSETS/"launcher-languages.json")
        for entry in manifest["files"]:
            raw=(cat.MOBILE/(entry["code"]+".json")).read_bytes().replace(b"\r\n",b"\n")
            self.assertEqual(hashlib.sha256(raw).hexdigest(),entry["sha256"])
            self.assertEqual(len(raw),entry["size"])
if __name__=="__main__":unittest.main()
