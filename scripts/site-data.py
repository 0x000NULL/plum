"""Plum's files for the Fruit Basket site (projects.ethanaldrich.net/site/fruit-basket/plum/).

usage: python scripts/site-data.py [--out target/site/plum] [--no-build] [--compat-only]
       python scripts/site-data.py --self-test

Writes, like Fig's:
- plum-win-x64-nightly.zip   the player built from HEAD with `--profile dist`, packaged as
                             release.yml packages Windows (plum-<commit>-windows-x64/)
- plum-win-x64-nightly.zip.sha256   `sha256sum --text` format
- NIGHTLY                    build (commit), date (UTC), platform, asset
- compat.txt                 title<TAB>serial<TAB>status<TAB>notes for the launcher

It never touches the site repo or deploys: copy the files into site/fruit-basket/plum/ (or hand
the zip to the site's publish-build.sh), then build, sign and deploy there.

compat.txt. Each [[title]] of tests/compat.toml has its status and note in STATUS below; a new
entry without one is an error, so every row is a decision. Entries for the same cart (sonic2,
sonic2-play and sonic2-pal) are one row, at the best status any of them reached, with the notes
of every entry at that status joined in file order. A game's releases are separate rows (the
region, the file name's first parenthesis), each with its own serial; the launcher matches by
serial first.
The title is the launcher's display_title of the cart's file name. The serial is the cart
header's product code ($180) as Plum's frontend reports it (`code_of`: "GM T-81406 -00" ->
"T-81406-00"), pinned in SERIAL so no cart is needed; with PLUM_ROMS set, --self-test checks
every pin against the cart. The status words are the launcher's: playable, in-game, menus, boots,
nothing. Nothing here is playable: no game has been finished on Plum.
"""
import argparse, datetime, hashlib, os, re, subprocess, sys, tomllib, zipfile

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RANK = {"nothing": 0, "boots": 1, "menus": 2, "in-game": 3, "playable": 4}
PACKAGE_FILES = ["README.md", "LICENSE", "QUICKSTART.md", "CHANGELOG.md"]

# compat.toml entry -> (status, note). Notes describe the furthest reviewed checkpoint.
STATUS = {
    "sonic2": ("menus", "the title screen"),
    "sor2": ("menus", "the title screen"),
    "gunstar": ("menus", "the title screen"),
    "ps4-save": ("in-game", "a new game saved in Piata; continues from the save after a power cycle"),
    "sonic2-play": ("in-game", "Emerald Hill Zone played on the 3-button pad: the run, the bridge, rings after a hit"),
    "ssf2": ("in-game", "a fight on the 6-button pad (Z is the heavy punch); Sega's bank mapper"),
    "nba-jam-te": ("menus", "the EEPROM passes its boot check; the title and the attract"),
    "vectorman": ("menus", "the title screen"),
    "sonic2-pal": ("menus", "PAL, 50 Hz: the title screen"),
}

# cart file name -> the header's product code, as code_of reports it.
SERIAL = {
    "Sonic The Hedgehog 2 (World) (Rev B).md": "00001051-02",
    "Streets of Rage 2 (USA).md": "MK-1054-00",
    "Gunstar Heroes (USA).md": "MK-01077-00",
    "Phantasy Star IV (USA).md": "MK-1307-00",
    "Super Street Fighter II (USA).md": "T-12056-00",
    "NBA Jam - Tournament Edition (World).md": "T-81406-00",
    "Vectorman (USA, Europe).md": "MK-1577-00",
}


def display_title(file_name):
    """The launcher's display_title (fruitBasketLauncer/src/library.rs)."""
    stem = os.path.splitext(os.path.basename(file_name))[0]
    out, depth = [], 0
    for c in stem:
        if c in "([":
            depth += 1
        elif c in ")]":
            depth = max(depth - 1, 0)
        elif depth == 0:
            out.append(c)
    parts = []
    for p in "".join(out).split(" - "):
        p = " ".join(p.split())
        head, sep, art = p.rpartition(", ")
        parts.append(f"{art} {head}" if sep and art in ("The", "A", "An") else p)
    return ": ".join(parts)


def region(file_name):
    """The release: the file name's first parenthesis, "USA" or "USA, Europe"."""
    m = re.search(r"\(([^)]*)\)", os.path.basename(file_name))
    return m[1] if m else ""


def norm(title):
    return "".join(c.lower() for c in title if c.isascii() and c.isalnum())


def code_of(product):
    """plum-frontend's code_of: drop the two-letter kind ("GM ") and every space."""
    p = product.strip()
    kind, sep, rest = p.partition(" ")
    body = rest if sep and len(kind) == 2 and kind.isascii() and kind.isalpha() and kind.isupper() else p
    code = "".join(body.split())
    return code or "CART"


def header_code(path):
    """The product code of a cart image (.md/.gen raw; .smd is not read here)."""
    with open(path, "rb") as f:
        f.seek(0x180)
        return code_of(f.read(14).decode("ascii", "replace"))


def compat_rows(titles=None, status=STATUS, serials=SERIAL):
    if titles is None:
        with open(os.path.join(root, "tests", "compat.toml"), "rb") as f:
            titles = tomllib.load(f)["title"]
    missing = [t["name"] for t in titles if t["name"] not in status]
    if missing:
        sys.exit(f"no STATUS entry for {', '.join(missing)}: add one in scripts/site-data.py")
    unpinned = sorted({t["file"] for t in titles if t["file"] not in serials})
    if unpinned:
        sys.exit(f"no SERIAL entry for {', '.join(unpinned)}: add one in scripts/site-data.py")
    best, codes = {}, {}
    for t in titles:
        st, note = status[t["name"]]
        title = display_title(t["file"])
        key = (norm(title), region(t["file"]))
        codes.setdefault(key, serials[t["file"]])
        if key not in best or RANK[st] > RANK[best[key][1]]:
            best[key] = (title, st, [note])
        elif RANK[st] == RANK[best[key][1]] and note not in best[key][2]:
            # several entries at the best status: every note, in file order
            best[key][2].append(note)
    rows = [(title, codes[k], st, "; ".join(notes)) for k, (title, st, notes) in best.items()]
    return sorted(rows, key=lambda r: (-RANK[r[2]], r[0].lower()))


def self_test():
    """The merge and serial rules, a title without a STATUS or SERIAL row is an error, and (with
    PLUM_ROMS) every SERIAL pin matches its cart."""
    f1 = "Game, The (USA).md"
    titles = [
        {"name": "a", "file": f1},
        {"name": "b", "file": f1},
        {"name": "c", "file": f1},
    ]
    status = {"a": ("menus", "menu"), "b": ("in-game", "level 1"), "c": ("in-game", "level 2")}
    serials = {f1: "MK-1234-00"}
    got = compat_rows(titles, status, serials)
    assert got == [("The Game", "MK-1234-00", "in-game", "level 1; level 2")], got
    eu = "Game, The (Europe).md"
    pal = compat_rows(titles + [{"name": "e", "file": eu}], status | {"e": ("menus", "PAL")},
                      serials | {eu: "MK-1234-50"})
    assert pal == got + [("The Game", "MK-1234-50", "menus", "PAL")], pal
    assert code_of("GM T-81406 -00") == "T-81406-00"
    assert code_of("GM 00001051-02 ") == "00001051-02"
    assert code_of("MK-1079 -00") == "MK-1079-00"
    assert code_of("   ") == "CART"
    assert display_title("NBA Jam - Tournament Edition (World).md") == "NBA Jam: Tournament Edition"
    for bad, msg in (([{"name": "d", "file": f1}], "no STATUS entry for d"),
                     ([{"name": "a", "file": "Other (USA).md"}], "no SERIAL entry for Other (USA).md")):
        try:
            compat_rows(titles + bad, status, serials)
        except SystemExit as e:
            assert msg in str(e), e
        else:
            raise AssertionError(f"expected: {msg}")
    compat_rows()  # every real compat.toml title has its row
    roms = os.environ.get("PLUM_ROMS")
    if roms:
        for name, code in SERIAL.items():
            got = header_code(os.path.join(roms, name))
            assert got == code, f"{name}: the header says {got}, SERIAL pins {code}"
        print(f"site-data self-test: ok ({len(SERIAL)} serials checked against PLUM_ROMS)")
    else:
        print("site-data self-test: ok (PLUM_ROMS unset: serials not checked against the carts)")


def git(*args):
    return subprocess.run(["git", *args], cwd=root, check=True, capture_output=True, text=True).stdout.strip()


def build_zip(out, commit, build):
    if build:
        subprocess.run(["cargo", "build", "--profile", "dist", "-p", "plum-frontend"], cwd=root, check=True)
    exe = os.path.join(root, "target", "dist", "plum.exe")
    if not os.path.exists(exe):
        sys.exit(f"no {exe}: run without --no-build")
    pkg = f"plum-{commit}-windows-x64"
    asset = os.path.join(out, "plum-win-x64-nightly.zip")
    with zipfile.ZipFile(asset, "w", zipfile.ZIP_DEFLATED) as z:
        for f in PACKAGE_FILES:
            z.write(os.path.join(root, f), f"{pkg}/{f}")
        z.write(exe, f"{pkg}/plum.exe")
    digest = hashlib.sha256(open(asset, "rb").read()).hexdigest()
    name = os.path.basename(asset)
    with open(asset + ".sha256", "w", newline="\n") as f:
        f.write(f"{digest}  {name}\n")
    date = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")
    with open(os.path.join(out, "NIGHTLY"), "w", newline="\n") as f:
        f.write(f"build\t{commit}\ndate\t{date}\nplatform\twindows-x64\nasset\t{name}\n")
    return name, digest


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=os.path.join(root, "target", "site", "plum"))
    ap.add_argument("--no-build", action="store_true", help="package the existing target/dist/plum.exe")
    ap.add_argument("--compat-only", action="store_true", help="write compat.txt only")
    ap.add_argument("--self-test", action="store_true", help="check the compat.txt rules, write nothing")
    a = ap.parse_args()
    if a.self_test:
        return self_test()
    os.makedirs(a.out, exist_ok=True)
    rows = compat_rows()
    with open(os.path.join(a.out, "compat.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("title\tserial\tstatus\tnotes\n")
        for title, code, status, note in rows:
            f.write(f"{title}\t{code}\t{status}\t{note}\n")
    counts = {s: sum(r[2] == s for r in rows) for s in RANK}
    print(f"compat.txt: {len(rows)} titles " + ", ".join(f"{s} {n}" for s, n in counts.items() if n))
    if a.compat_only:
        return
    if git("status", "--porcelain", "--untracked-files=no"):
        print("warning: the working tree has changes; the nightly is not exactly HEAD", file=sys.stderr)
    commit = git("rev-parse", "--short=7", "HEAD")
    name, digest = build_zip(a.out, commit, not a.no_build)
    print(f"{name}: build {commit}, sha256 {digest}")
    print(f"written to {a.out}")


if __name__ == "__main__":
    main()
