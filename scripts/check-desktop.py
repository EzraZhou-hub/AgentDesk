"""Test empty state and isolated synthetic logs in a hidden WebView2 profile."""
from datetime import date, timedelta
import json
import tempfile
import os
import subprocess
import sys
import time
from pathlib import Path

from playwright.sync_api import sync_playwright

sys.stdout.reconfigure(encoding="utf-8")

root = Path(__file__).resolve().parents[1]
scratch = root / ".local"
scratch.mkdir(exist_ok=True)
temp = tempfile.TemporaryDirectory(prefix="ui-", dir=scratch)
profile = Path(temp.name)
exe = root / "target/debug/agentdesk.exe"
settings = os.environ.copy()
auto = "--auto" in sys.argv
# Never point automated UI tests at the developer's Codex directory.
home = profile / "mock codex"
settings["CODEX_HOME"] = str(home)
data = profile / "app"
data.mkdir()
sessions = home / "sessions"
def write_session():
    sessions.mkdir(parents=True, exist_ok=True)
    fixture = (root / "fixtures/minimal/a.jsonl").read_text(encoding="utf8")
    (sessions / "synthetic.jsonl").write_text(
        fixture.replace("2026-12-15", date.today().isoformat()), encoding="utf8"
    )

def write_week():
    sessions.mkdir(parents=True, exist_ok=True)
    for file in (root / "fixtures/dashboard").glob("*.jsonl"):
        rows = [json.loads(line) for line in file.read_text(encoding="utf8").splitlines()]
        # Ordinary log mode needs a first observation before any deltas.
        fixture = rows[0]["payload"].pop("agentdesk_fixture", None)
        if fixture:
            rows.insert(2, {"timestamp": rows[0]["timestamp"], "type": "event_msg",
                            "payload": {"type": "token_count", "info": {"total_token_usage": fixture["baseline"]}}})
        for row in rows:
            stamp = row["timestamp"]
            delta = date(2026, 12, 15) - date.fromisoformat(stamp[:10])
            row["timestamp"] = (date.today() - delta).isoformat() + stamp[10:]
        (sessions / file.name).write_text("".join(json.dumps(row) + "\n" for row in rows), encoding="utf8")

if auto:
    write_session()
else:
    write_week()
scale = "--scale-125" in sys.argv
settings["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (
    "--remote-debugging-port=0 --remote-debugging-address=127.0.0.1 "
    "--disable-background-timer-throttling --disable-renderer-backgrounding "
    "--disable-backgrounding-occluded-windows"
    + (" --force-device-scale-factor=1.25" if scale else "")
)
audit = os.getenv("AGENTDESK_AUDIT")
shots = scratch / "ui-preview" if "--screenshots" in sys.argv else profile
shots.mkdir(exist_ok=True)
args = [str(exe), "--ui-test", "--data-dir", str(data)]
process = subprocess.Popen(args,
                           env=settings, creationflags=subprocess.CREATE_NO_WINDOW)
try:
    port_file = data / "webview/EBWebView/DevToolsActivePort"
    for _ in range(120):
        if port_file.exists() and port_file.stat().st_size:
            break
        time.sleep(.1)
    port = int(port_file.read_text().splitlines()[0])
    with sync_playwright() as pw:
        browser = pw.chromium.connect_over_cdp(f"http://127.0.0.1:{port}")
        page = browser.contexts[0].pages[0]
        page.set_default_timeout(5000)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        if scale:
            assert page.evaluate("window.devicePixelRatio") == 1.25
            print("WebView2 devicePixelRatio=1.25")
        print("test profile", profile)
        click = lambda sel: page.locator(sel).first.evaluate("el=>el.click()")
        wait = lambda sel: page.locator(sel).first.wait_for(state="attached")
        if auto:
            wait('[data-total="700"]')
            assert "Codex 会话" in page.locator(".sub").inner_text()
            click("nav button:last-child")
            wait(".source")
            assert str(sessions) in page.locator(".source").inner_text()
            assert page.locator(".autoStart input").is_checked()
            page.reload()
            wait('[data-total="700"]')
            click("nav button:last-child")
            wait(".source")
            assert "复用 1" in page.locator(".source").inner_text()
            click(".autoStart input")
            page.reload()
            wait('[data-total="0"]')
            wait('.empty')
            if "--screenshots" in sys.argv:
                page.screenshot(path=shots/"empty.png")
            assert "合成样例" not in page.locator("body").inner_text()
            click("nav button:last-child")
            wait(".source")
            assert not page.locator(".autoStart input").is_checked()
            click(".autoStart input")
            click(".source .tools button:first-child")
            wait('[data-total="700"]')
            click("nav button:last-child")
            wait(".source .danger")
            click(".source .danger")
            wait("dialog .danger")
            click("dialog .danger")
            wait('[data-total="0"]')
            wait('.empty')
            assert "合成样例" not in page.locator("body").inner_text()
            sessions.rename(home / "offline")
            page.reload()
            wait('[role="alert"]')
            wait('[data-total="0"]')
            wait('.empty')
            assert "合成样例" not in page.locator("body").inner_text()
            assert "未加载本机 Codex 会话" in page.locator('[role="alert"]').inner_text()
            write_session()
            click("nav button:last-child")
            wait(".source")
            click(".source .tools button:first-child")
            wait('[data-total="700"]')
            assert not page.locator('[role="alert"]').count()
            sessions.rename(home / "isolated")
            write_week()
            page.reload()
            print("codex-auto-ok")
        wait('[data-total="1088049"]')
        wait("canvas")
        assert "思考强度 中、高" in page.locator(".modelList").inner_text()
        click(".ranking .tabs button:nth-child(2)")
        assert "思考强度 中、高" in page.locator(".ranking").inner_text()
        click(".ranking .tabs button:first-child")
        cdp = page.context.new_cdp_session(page) if scale else None

        def resize(width, height):
            # Playwright's set_viewport_size resets WebView2's scale factor to 1.
            if cdp:
                cdp.send("Emulation.setDeviceMetricsOverride", {
                    "width": width, "height": height, "deviceScaleFactor": 1.25, "mobile": False,
                })
                assert abs(page.evaluate("devicePixelRatio") - 1.25) < .001
            else:
                page.set_viewport_size({"width": width, "height": height})

        for width, height in [(1280,900),(1001,760),(990,760),(780,660),(770,600)]:
            resize(width, height)
            for theme in ["light","dark"]:
                if page.get_attribute("html","data-fd-theme") != theme:
                    click(".sideBottom button")
                page.wait_for_timeout(380)
                print(page.evaluate("()=>[innerWidth,innerHeight,document.documentElement.clientWidth,document.documentElement.scrollWidth,devicePixelRatio]"),theme)
                assert page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth")
                if audit:
                    result = page.evaluate(Path(audit).read_text(encoding="utf8"))
                    print(result["summary"])
                    if "--screenshots" in sys.argv:
                        (shots/f"{theme}-{width}.json").write_text(json.dumps(result, ensure_ascii=False), encoding="utf8")
                if width in (780,1280) or "--screenshots" in sys.argv:
                    assert page.locator(".choose svg").is_visible()
                    assert page.locator(".spark").count()==4
                    page.screenshot(path=shots/f"{theme}-{width}.png",timeout=5000)
        resize(1280, 900)
        click(".sideBottom button")
        page.wait_for_timeout(400)
        page.emulate_media(reduced_motion="reduce")
        assert page.evaluate("matchMedia('(prefers-reduced-motion: reduce)').matches")
        page.locator(".chartMode button:last-child").focus()
        page.keyboard.press("Enter")
        wait(".chartMode button:last-child[aria-pressed=true]")
        assert "输出" in page.locator(".legend").inner_text()
        if "--screenshots" in sys.argv:
            page.screenshot(path=shots/"bars.png")
        click(".chartMode button")
        search = page.locator(".search input")
        search.fill("ATLAS")
        assert page.locator(".rankRow.item").count() == 1
        search.fill("not-a-project")
        wait(".noMatches")
        page.keyboard.press("Escape")
        page.wait_for_function("document.querySelectorAll('.rankRow.item').length === 5")
        peak = (date.today() - timedelta(days=1)).isoformat()
        page.locator(f'[aria-label^="{peak}"]').focus()
        page.keyboard.press("Enter")
        wait('[data-total="292065"]')
        click(".rankRow.item")
        wait(".chips button:nth-child(2)")
        wait(".rankRow.item .share")
        click(".ranking .tabs button:last-child")
        page.wait_for_function("document.querySelector('.rankName').textContent.includes('atlas-')")
        click(".rankRow.item")
        wait(".eventRow.item")
        assert "高（high）" in page.locator(".eventRow.item").first.inner_text()
        page.locator(".eventRow.item").first.focus()
        page.keyboard.press("Enter")
        wait("dialog[open]")
        page.wait_for_timeout(250)
        print(page.locator("dialog").inner_text()[:220])
        assert "atlas-01.jsonl" in page.locator("dialog").inner_text()
        assert "高（high）" in page.locator("dialog").inner_text()
        page.screenshot(path=shots/"detail.png")
        page.keyboard.press("Escape")
        page.locator("dialog").wait_for(state="detached")
        assert page.evaluate("document.activeElement.matches('.eventRow.item')")
        click(".chips .link")
        wait(".pagination")
        click(".pagination button:last-child")
        page.wait_for_function("document.querySelector('.pagination').innerText.includes('2 / 6')")
        click("nav button")
        wait('[data-total="1088049"]')
        click(".notice button:nth-child(2)")
        wait(".eventRow .review")
        if "--screenshots" in sys.argv:
            page.screenshot(path=shots/"events.png")
        click("nav button")
        wait(".notice")
        click(".notice button:nth-child(3)")
        wait(".file small")
        if "--screenshots" in sys.argv:
            page.screenshot(path=shots/"source.png")
        assert "完整副本" in page.locator(".file small").first.inner_text()
        click("nav button")
        wait(".fd-segmented")
        click(".fd-segmented input")
        wait('[data-total="165094"]')
        page.locator('input[type=date]').fill("2025-01-01")
        wait('.empty')
        assert "没有可确认" in page.locator('.empty').inner_text()
        click('.fd-segmented label:last-child input')
        wait('[data-total="1088049"]')
        page.wait_for_function("document.querySelectorAll('.hit button').length === 30")
        if "--screenshots" in sys.argv:
            page.screenshot(path=shots/"month.png")
        click('[aria-label="刷新"]')
        page.wait_for_timeout(500)
        assert not page.locator('[role="alert"]').count()
        assert not errors, errors
        print("desktop-flow-ok")
        page.evaluate("document.title='agentdesk-smoke-ok'")
        process.wait(8)
finally:
    if process.poll() is None:
        process.terminate()
        process.wait(8)
    if profile.resolve().parent == scratch.resolve() and profile.name.startswith("ui-"):
        # WebView2 can keep the profile lock briefly after the window exits.
        for attempt in range(41):
            try:
                temp.cleanup()
                break
            except PermissionError:
                if attempt == 40:
                    raise
                time.sleep(0.25)
