import json, os, socket, struct, subprocess, sys, tempfile, threading, time, traceback, zlib
import pyautogui
from PIL import ImageGrab
pyautogui.FAILSAFE = False
pyautogui.PAUSE = 0
WIN = sys.platform == "win32"
exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
os.makedirs(out, exist_ok=True)
W, H = pyautogui.size()
EXT = {"red": (230, 40, 40), "blue": (30, 90, 240), "green": (20, 170, 70), "orange": (250, 140, 0), "pink": (250, 60, 170), "purple": (130, 50, 210), "teal": (0, 170, 180), "yellow": (245, 210, 0), "brown": (130, 80, 40), "white": (170, 255, 0)}
KEYS = {"blue": "Alt+Shift+B", "white": "Alt+Shift+W"}
POPUP = {n: tuple(255 - (255 - c) // 3 for c in rgb) for n, rgb in EXT.items()}
if WIN:
    base = os.path.join(os.path.realpath(tempfile.gettempdir()), "ardia-film-" + os.urandom(6).hex()); os.mkdir(base)
else: base = tempfile.mkdtemp(prefix="ax", dir=os.path.expanduser("~"))
data = os.path.join(base, "d")
os.mkdir(data) if WIN else os.mkdir(data, 0o700)
def png(rgb):
    raw = b"".join(b"\0" + bytes(rgb) * 32 for _ in range(32))
    ch = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", 32, 32, 8, 2, 0, 0, 0)) + ch(b"IDAT", zlib.compress(raw)) + ch(b"IEND", b"")
dirs = []
for n, rgb in EXT.items():
    d = os.path.join(base, "e", n); os.makedirs(d); dirs.append(d)
    open(os.path.join(d, "i.png"), "wb").write(png(rgb))
    open(os.path.join(d, "p.html"), "w").write(f'<body style="width:260px;height:120px;margin:0;font:bold 18px sans-serif;background:rgb{POPUP[n]}"><p style="padding:12px;margin:0">{n} popup</p></body>')
    m = {"manifest_version": 3, "name": f"Sample {n}", "version": "1.0", "icons": {"32": "i.png"}, "action": {"default_popup": "p.html", "default_icon": "i.png"}}
    if n in KEYS: m["commands"] = {"_execute_action": {"suggested_key": {"default": KEYS[n]}}}
    if n in KEYS:
        m["background"] = {"service_worker": "b.js"}
        open(os.path.join(d, "b.js"), "w").write('chrome.runtime.onInstalled.addListener(async()=>{const c=await chrome.commands.getAll();chrome.tabs.create({active:false,url:"https://example.net/?%s="+encodeURIComponent(JSON.stringify(c.map(x=>x.name+":"+x.shortcut)))})})' % n)
    json.dump(m, open(os.path.join(d, "manifest.json"), "w"))
settings = {"defaultProfileId": "default", "onboardingCompleted": True, "cliControl": True, "restoreSession": True, "warnBeforeQuitting": False, "warnBeforeClosingWindow": False, "warnBeforeClosingLastTab": False, "addressBar": "sidebar", "sidebarWidth": 249}
seed = {"version": 2, "profileOrder": ["default"], "windowOrder": ["w1"], "focusedWindowId": "w1", "profiles": {"default": {"id": "default", "name": "Personal", "color": "#E8833A", "icon": None, "createdAt": 1}},
        "windows": [{"id": "w1", "profileId": "default", "incognito": False, "sidebarOpen": True, "frame": [8, 8, min(W - 16, 1200), H - 80], "createdAt": 1, "tabIds": [], "activeTabIds": {}}],
        "tabs": [], "groups": [], "splits": [], "closedTabs": [], "closedWindows": [], "closedGroups": [], "cleanedTabs": [], "settings": settings}
json.dump(seed, open(os.path.join(data, "session.json"), "w"))
env = dict(os.environ, ARDIA_DATA_DIR=data, RUST_LOG="info", RUST_BACKTRACE="1")
proc = subprocess.Popen([exe, "--no-onboarding", "--load-extension=" + ",".join(dirs), "--disable-features=DisableLoadExtensionCommandLineSwitch"], env=env, cwd=os.path.dirname(exe), stdin=subprocess.DEVNULL, stdout=open(os.path.join(out, "stdout.log"), "wb"), stderr=open(os.path.join(out, "stderr.log"), "wb"))
pipe = None
def connect():
    global pipe
    end = time.time() + 90
    while time.time() < end:
        if proc.poll() is not None: raise RuntimeError(f"Ardia exited with {proc.returncode}")
        try:
            if WIN:
                slot = next(l.strip() for l in open(os.path.join(data, "ardia.pipes")) if len(l.strip()) == 32)
                name = next(p for p in os.listdir(r"\\.\pipe") if "ardia-control-" in p and p.endswith(slot))
                pipe = open("\\\\.\\pipe\\" + name, "r+b", buffering=0)
            else:
                s = socket.socket(socket.AF_UNIX); s.settimeout(30); s.connect(os.path.join(data, "ArdiaControl.sock")); pipe = s
            return
        except (OSError, StopIteration): time.sleep(.3)
    raise RuntimeError("no control channel")
def call(method, **params):
    b = (json.dumps({"id": 1, "method": method, "params": params}) + "\n").encode()
    pipe.write(b) if WIN else pipe.sendall(b)
    r = b""
    while not r.endswith(b"\n"):
        d = pipe.read(65536) if WIN else pipe.recv(65536)
        if not d: raise RuntimeError(f"{method}: closed")
        r += d
    r = json.loads(r)
    if r.get("error"): say(f"  {method} error: {json.dumps(r['error'])[:300]}")
    return r.get("result")
log, checks = [], []
def say(t): print(t, flush=True); log.append(t)
def check(name, ok, detail=""):
    checks.append(bool(ok)); say(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}")
def find(rgb, tol=10, least=40, right=None):
    im = ImageGrab.grab().convert("RGB"); px = im.load(); xs, ys = [], []
    for y in range(0, im.height, 2):
        for x in range(0, right or im.width, 2):
            p = px[x, y]
            if abs(p[0] - rgb[0]) <= tol and abs(p[1] - rgb[1]) <= tol and abs(p[2] - rgb[2]) <= tol: xs.append(x); ys.append(y)
    if len(xs) * 4 < least: return None
    return (min(xs), min(ys), max(xs) + 1, max(ys) + 1)
mid = lambda b: ((b[0] + b[2]) / 2, (b[1] + b[3]) / 2)
def icons(): return {n: mid(b) for n, rgb in EXT.items() if (b := find(rgb, right=330))}
def popup(n, wait=6):
    end = time.time() + wait
    while time.time() < end:
        if b := find(POPUP[n], tol=6, least=6000): return b
        time.sleep(.25)
def gone(n): time.sleep(.6); return find(POPUP[n], tol=6, least=6000) is None
def shot(n): ImageGrab.grab().save(os.path.join(out, n + ".png"))
def go(p, d=.25): pyautogui.moveTo(p[0], p[1], duration=d)
def click(p): go(p); time.sleep(.1); pyautogui.click()
def drag(a, b):
    go(a); pyautogui.mouseDown(); time.sleep(.15)
    for i in range(1, 21): pyautogui.moveTo(a[0] + (b[0] - a[0]) * i / 20, a[1] + (b[1] - a[1]) * i / 20); time.sleep(.02)
    time.sleep(.2); pyautogui.mouseUp(); time.sleep(1)
def page(): click((W * .7, H * .85)); time.sleep(.6)
def keys(k):
    for d in ("alt", "shift", k): pyautogui.keyDown(d); time.sleep(.06)
    for d in (k, "shift", "alt"): pyautogui.keyUp(d); time.sleep(.06)
def bar(n):
    pyautogui.hotkey("ctrl", "t"); time.sleep(1); pyautogui.write(f"Sample {n}", interval=.04); time.sleep(1.5); shot(f"bar-{n}-{len(log)}"); pyautogui.press("enter")
def order(at): return [n for n, p in sorted(at.items(), key=lambda kv: (round(kv[1][1] / 12), kv[1][0]))]
rec = None
try:
    connect(); call("hello", protocol=4)
    end = time.time() + 60
    while time.time() < end:
        st = call("status")
        if st.get("started") and st.get("windows", 0) >= 1: break
        time.sleep(.3)
    say(f"status {json.dumps(st)[:300]}  screen {W}x{H}")
    for u, how in (("https://example.com/", "tile"), ("https://www.wikipedia.org/", "tile"), ("https://www.rust-lang.org/", "row"), ("https://example.org/", None)):
        call("new_tab", url=u); time.sleep(3)
        t = [x for x in call("tabs.list") if x["active"]][0]
        if how: call("apply", ops=[{"op": "tab.pin", "tabs": [t["id"]], "as": how}])
    for _ in range(12):
        ex = call("extensions.list"); ex = ex if isinstance(ex, list) else (ex or {}).get("extensions", [])
        if sum(e["name"].startswith("Sample ") for e in ex) == 10: break
        time.sleep(2)
    ids = {e["name"].replace("Sample ", ""): e["id"] for e in ex if e["name"].startswith("Sample ")}
    check("all ten sample extensions load", len(ids) == 10, str(sorted(ids)))
    for n in EXT: call("extensions.setPinned", id=ids[n], pinned=n != "white")
    from urllib.parse import unquote
    say("registered shortcuts: " + str([unquote(t["url"]) for t in call("tabs.list") if "example.net" in t["url"]]))
    for t in call("tabs.list"):
        if "example.net" in t["url"]: call("apply", ops=[{"op": "tab.close", "tabs": [t["id"]]}])
    time.sleep(1.5); page(); keys("w"); b = popup("white"); shot("00-shortcut-setting-off"); say(f"BASELINE  with the setting off, the shortcut opens {b}")
    bar("white"); b = popup("white"); time.sleep(1); shot("00-bar-setting-off"); say(f"BASELINE  with the setting off, the command bar opens {b}")
    pyautogui.press("escape"); say(f"BASELINE  with the setting off, Escape closes it: {gone('white')}")
    if not gone("white"): page(); say(f"BASELINE  with the setting off, a click on the page closes it: {gone('white')}")
    go((W * .55, H * .6)); time.sleep(.5); shot("01-setting-off")
    rec = subprocess.Popen(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y"] + (["-f", "gdigrab", "-framerate", "30", "-i", "desktop"] if WIN else ["-f", "x11grab", "-framerate", "30", "-video_size", f"{W}x{H}", "-i", os.environ["DISPLAY"]]) + ["-c:v", "libx264", "-preset", "ultrafast", "-crf", "20", "-pix_fmt", "yuv420p", os.path.join(out, "film.mp4")], stdin=subprocess.PIPE)
    time.sleep(1.5)
    call("settings.set", values={"sidebarExtensionRow": True}); time.sleep(1.5); shot("02-setting-on")
    at = icons(); say(f"icons {at}")
    check("nine pinned icons show, the unpinned one doesn't", len(at) == 9 and "white" not in at, str(order(at)))
    rows = sorted({round(p[1] / 12) for p in at.values()}); check("they wrap onto two rows", len(rows) == 2, str(rows))
    click(at["blue"]); b = popup("blue"); shot("03-popup"); check("a click opens the popup under its icon", b and abs(b[1] - at["blue"][1]) < 60 and b[0] < 330, f"{b}")
    click(at["red"]); b = popup("red"); shot("04-switched"); check("one click switches to another popup", b and gone("blue"), f"{b}")
    click(at["red"]); check("a second click closes it", gone("red"))
    first, before = order(at)[0], order(at); last = order(at)[4]
    drag(at[last], (at[first][0] - 4, at[first][1])); now = icons(); shot("05-reordered"); check("dragging within a row reorders", order(now)[0] == last, f"{before} -> {order(now)}")
    tail = order(now)[-1]; target = order(now)[2]; before = order(now)
    drag(now[tail], now[target]); at = icons(); shot("06-between-rows"); check("dragging between rows reorders", order(at)[2] == tail, f"{before} -> {order(at)}")
    page(); keys("w"); b = popup("white", 3); say(f"shortcut with the setting on: {b}")
    if not b: bar("white"); b = popup("white")
    shot("07-unpinned"); check("an unpinned extension opens under the row", b and b[0] < 330 and b[1] < max(p[1] for p in at.values()) + 60, f"{b}")
    pyautogui.press("escape"); say(f"with the setting on, Escape closes it: {gone('white')}")
    if not gone("white"): page()
    check("the popup closes", b and gone("white"))
    pyautogui.hotkey("ctrl", "s"); time.sleep(1.2); hidden = len(icons()); shot("08-sidebar-closed"); say(f"icons with the sidebar closed: {hidden}")
    if hidden: call("run", command="toggleSidebar"); time.sleep(1.2); hidden = len(icons())
    check("the sidebar closes", hidden == 0)
    for n in ("blue", "white"):
        page(); keys(n[0]); b = popup(n, 3); say(f"shortcut with the sidebar closed: {b}")
        if not b: bar(n); b = popup(n)
        time.sleep(1); shot(f"09-closed-{n}"); check(f"with the sidebar closed, {n} opens at its edge and the sidebar stays closed", b and b[0] < 80 and len([k for k in icons() if k != n]) == 0, f"{b}")
        pyautogui.press("escape"); time.sleep(.6)
        if not gone(n): page()
    check("Ardia is still running", proc.poll() is None)
except Exception:
    checks.append(False); say(traceback.format_exc()); shot("stopped")
finally:
    if rec:
        try: rec.communicate(b"q", timeout=20)
        except Exception: rec.kill()
    proc.kill()
    say(f"{sum(checks)}/{len(checks)} checks passed")
    open(os.path.join(out, "steps.txt"), "w", encoding="utf-8").write("\n".join(log))
sys.exit(0 if checks and all(checks) else 1)
