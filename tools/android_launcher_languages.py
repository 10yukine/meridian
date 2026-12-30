#!/usr/bin/env python3
"""Regenerate or audit Android's small, offline, signed launcher tables. No network or build."""
import argparse, csv, json, re, unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "crates/horizon-client/src/mobile_launcher"
ASSETS = ROOT / "crates/meridian-launcher/assets"
MOBILE = ROOT / "lang"
UPSTREAM = ROOT / "launcher/lang"
OVERRIDES = ASSETS / "android-language-edits"
OUT = ASSETS / "android-lang"
PAT = re.compile(r'\btrf?\(\s*"((?:\\.|[^"\\])*)"', re.S)
PH = re.compile(r"\{[a-zA-Z_][a-zA-Z_0-9]*\}")

# Keys selected in match arms, arrays or presenter metadata rather than tr("...").
DYNAMIC = {"Home", "Search", "Profiles", "Skins", "Packs", "Shaders", "Mods", "Sort",
    "Account", "Add account", "Language", "Launcher", "Game", "Files", "Appearance", "Theme",
    "Game Logs", "Settings", "More", "Discord", "Share", "System sharing is disabled in Offline QA.",
    "Could not prepare the share image.", "Could not load the bundled language.",
    "Checking game files", "Downloading game files", "Verifying game files", "Preparing game files",
    "By name", "By mod count", "Recents", "Version", "Refresh", "Save", "Check", "Download",
    "Verify", "Prepare", "Back", "No mods", "{count} mods", "1 mod", "Create", "Account details",
    "Meridian", "Checking", "Downloading", "Verifying", "Preparing", "Paused", "Resume",
    "Installed mods", "Open", "Inspect", "Details", "Cancel",
    "Could not save the selected language.", "Couldn't open the share sheet",
    "There is no published Android release yet.", "Meridian Violet", "Emerald Green", "Glacier Blue",
    "Cherry Blossom", "Sunset Gold", "Redstone", "Battery 60", "Balanced", "Max FPS", "System",
    "60 Hz", "90 Hz", "120 Hz", "Copy image", "Image copied",
    "Sharing interrupted. Tap again to retry.", "Tap again to retry", "Could not copy image",
    "Preparing image…", "No playtime recorded", "Playtime: {time}", "Estimating…", "Imported files aren’t included", "Imported mod", "Not shared"}
# Explicit semantic equivalents, never machine fuzzy-match or substitute user data.
ALIASES = {
    "Continue with Microsoft": "Sign in with Microsoft",
    "Continue with Ely.by": "Sign in with Ely.by",
    "MICROSOFT SIGN-IN": "Sign in with Microsoft",
    "Play offline": "Play Offline",
    "Pixel font": "Pixel",
    "Game Logs": "Game log",
    "Try again": "Try Again",
    "Create modded profile": "Create Modded Profile",
    "Create profile": "New Profile",
    "Downloading game files": "Downloading",
    "Checking game files": "Checking installed game files",
    "Preparing game files": "Preparing runtime resources",
    "Delete profile": "Delete Profile",
    "No mods installed": "No mods in this profile yet",
    "Use offline": "Use Offline Account",
    "No file picker is available on this device.": "This device has no file picker.",
    "2FA code": "2FA Code (Optional)",
    "Game logs": "Game log",
    "Login method": "Sign-in method",
    "Log out": "Sign out",
}
def read(path):
    if not path.exists(): return {}
    return json.loads(path.read_text(encoding="utf-8-sig"))
def canon(text):
    return " ".join(unicodedata.normalize("NFC", text).casefold().replace("...", "…").split())
def unpack(s):
    s=re.sub(r"\\\r?\n\s*", "", s)
    s=re.sub(r"\\u\{([0-9a-fA-F_]+)\}",lambda m: chr(int(m[1].replace("_",""),16)),s)
    return re.sub(r'\\(["\\nrt])',lambda m:{'n':'\n','r':'\r','t':'\t'}.get(m[1],m[1]),s)
def good(k,v):
    return isinstance(v,str) and v.strip() and sorted(PH.findall(k))==sorted(PH.findall(v)) and "\ufffd" not in v
def source_keys():
    k=set(DYNAMIC)
    for f in APP.rglob("*.rs"):
        if "tests" in f.stem or f.stem=="offline_fixture": continue
        s=f.read_text(encoding="utf-8")
        k.update(unpack(m.group(1)) for m in PAT.finditer(s))
        # Include labels selected dynamically through tr(if ...) and tr(match ...).
        for start in re.finditer(r"\btr\(\s*(?:if|match)\b",s):
            depth=1
            for m in re.finditer(r'"((?:\\.|[^"\\])*)"|([()])',s[start.end():], re.S):
                if m.group(2):
                    depth += 1 if m.group(2) == "(" else -1
                    if depth == 0: break
                elif m.group(1): k.add(unpack(m.group(1)))

    return k
def main():
    ap=argparse.ArgumentParser();ap.add_argument("--check",action="store_true")
    ap.add_argument("--missing",metavar="CODE"); ap.add_argument("--report",action="store_true",help="read-only JSON counts by language"); ap.add_argument("--gaps", action="store_true", help="read-only JSON of outstanding terms by language"); a=ap.parse_args()
    locales=[e["code"] for e in read(ASSETS/"launcher-languages.json")["files"]]
    assert len(set(locales))==86
    keys=source_keys()
    # Don't diagnose brand names as untranslated.
    brand={"Minecraft","Meridian","Ely.by","Discord","Microsoft","Pojav / Amethyst","ZIP","60 Hz","90 Hz","120 Hz"}
    with (OVERRIDES / "navigation.tsv").open(encoding="utf-8", newline="") as f:
        nav={row.pop("code"):row for row in csv.DictReader(f, delimiter="\t")}
    assert set(nav) == set(locales), "navigation must cover every offered language"
    with (OVERRIDES / "share-status.tsv").open(encoding="utf-8", newline="") as f:
        share={row.pop("code"):row for row in csv.DictReader(f, delimiter="\t")}
    assert set(share)==set(locales), "share feedback must cover every offered locale"
    with (OVERRIDES / "playtime.tsv").open(encoding="utf-8", newline="") as f:
        playtime={row.pop("code"):row for row in csv.DictReader(f, delimiter="\t")}
    assert set(playtime)==set(locales)
    with (OVERRIDES / "import-warnings.tsv").open(encoding="utf-8", newline="") as f:
        notices={row.pop("code"):row for row in csv.DictReader(f, delimiter="\t")}
    assert set(notices)==set(locales)
    with (OVERRIDES / "share-fallback.tsv").open(encoding="utf-8", newline="") as f:
        share_fallback={row.pop("code"):row for row in csv.DictReader(f, delimiter="\t")}
    assert set(share_fallback) <= set(locales)
    missing={}; expected=set(); coverage={}
    for code in locales:
        loc=read(MOBILE/f"{code}.json"); prior=read(UPSTREAM/f"{code}.json")
        edits={**notices[code], **playtime[code], **share[code], **nav[code], **read(OVERRIDES/f"{code}.json")}
        authored_draft=read(OVERRIDES/"authored"/f"{code}.json")
        supplemental=read(OVERRIDES/"supplement"/f"{code}.json")
        bank={**prior,**loc}
        norm={}
        for k,v in bank.items():
            if good(k,v):
                nk=canon(k)
                if nk in norm and norm[nk]!=v: norm[nk]=None
                else: norm[nk]=v
        table={k:v for k,v in loc.items() if good(k,v)}
        absent=[]
        for k in sorted(keys | set(edits)):
            alias=ALIASES.get(k)
            possibilities=[edits.get(k),bank.get(k),norm.get(canon(k))]
            if alias: possibilities+= [edits.get(alias),bank.get(alias),norm.get(canon(alias))]
            # Newly drafted text only fills genuine gaps. Existing project copy wins.
            possibilities += [supplemental.get(k),authored_draft.get(k),share_fallback.get(code,{}).get(k)]
            v=next((v for v in possibilities if good(k,v)),None)
            if v is None and k in brand: v=k
            if v is None: absent.append(k)
            else: table[k]=v
        for drafts in (supplemental,authored_draft):
            if set(drafts)-keys or not all(good(k,v) for k,v in drafts.items()):
                raise SystemExit(f"invalid or stale Android draft entries: {code}")
        if not all(good(k,v) for k,v in edits.items()):
            raise SystemExit(f"invalid placeholders or empty translation: {code}")
        target=OUT/f"{code}.json";expected.add(target.name)
        contents=json.dumps(dict(sorted(table.items())),ensure_ascii=False,indent=2)+"\n"
        if a.check or a.report or a.missing or a.gaps:
            if not target.exists() or target.read_text(encoding="utf-8")!=contents:
                raise SystemExit(f"stale Android table: {code}")
        else:
            OUT.mkdir(exist_ok=True);target.write_text(contents,encoding="utf-8",newline="\n")
        missing[code]=absent;coverage[code]=len(keys)-len(set(absent)&keys)
    if {p.name for p in OUT.glob("*.json")} != expected: raise SystemExit("unexpected Android pack set")
    if a.report:
        print(json.dumps({"template_count":len(keys),"locale_count":len(locales),"complete":sum(n==len(keys) for n in coverage.values()),"present":sum(coverage.values()),"possible":len(locales)*len(keys),"locales":coverage},indent=2))
    elif a.gaps: print(json.dumps({code: labels for code, labels in missing.items() if labels},ensure_ascii=False,indent=2))
    elif a.missing: print(json.dumps(missing[a.missing],ensure_ascii=False,indent=2))
    else:
        print(f"{len(locales)} signed-source catalogs; {len(keys)} inventoried keys; {sum(coverage.values())}/{len(locales)*len(keys)} backed by nonempty placeholder-safe entries; English is the honest fallback for missing entries.")
        print(f"Per-locale range: {min(coverage.values())}–{max(coverage.values())}; use --missing CODE for exact outstanding keys.")
if __name__=="__main__": main()
