"""Test empty state and isolated synthetic logs in a hidden WebView2 profile."""
from datetime import date, datetime, timedelta
import json
import re
import tempfile
import os
import subprocess
import sys
import time
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

sys.stdout.reconfigure(encoding="utf-8")

root = Path(__file__).resolve().parents[1]
scratch = root / ".local"
scratch.mkdir(exist_ok=True)
temp = tempfile.TemporaryDirectory(prefix="ui-", dir=scratch)
profile = Path(temp.name)
exe = root / "target/debug/agentdesk.exe"
settings = os.environ.copy()
# Even an empty value moves the profile, so the app refuses to start with one.
settings.pop("WEBVIEW2_USER_DATA_FOLDER", None)
auto = "--auto" in sys.argv
quota = "--quota" in sys.argv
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

class Codex:
    """Writes a log the way Codex does: row by row through one open handle."""
    logs = []
    def __init__(self, name, model, effort, minutes_ago=0, project="Live", provider="openai"):
        self.file = open(sessions / f"{name}.jsonl", "x", encoding="utf8", newline="\n")
        self.logs.append(self.file)
        self.model, self.effort, self.ago, self.total = model, effort, minutes_ago, 0
        self.cwd = "D:\\Projects\\" + project
        self.row("session_meta", id=name, cwd=self.cwd, model_provider=provider)
    def row(self, kind, **payload):
        stamp = (datetime.now().astimezone() - timedelta(minutes=self.ago)).isoformat()
        self.file.write(json.dumps({"timestamp": stamp, "type": kind, "payload": payload}) + "\n")
        self.file.flush()
    def start(self):
        self.row("event_msg", type="task_started", turn_id="t", model_context_window=1000)
        self.row("turn_context", turn_id="t", cwd=self.cwd, model=self.model, effort=self.effort)
    def call(self, tokens, *windows):
        """Each window is its length in minutes, the percent used and its reset time."""
        self.total += tokens
        usage = lambda n: {"input_tokens": n, "cached_input_tokens": 0, "output_tokens": 0,
                           "reasoning_output_tokens": 0, "total_tokens": n}
        named = [dict(zip(("window_minutes", "used_percent", "resets_at"), w)) for w in windows]
        limits = dict(zip(("primary", "secondary"), named + [None, None]), limit_id="codex")
        self.row("event_msg", type="token_count", info={"total_token_usage": usage(self.total),
                 "last_token_usage": usage(tokens), "model_context_window": 1000},
                 rate_limits=limits if named else None)
    def end(self):
        self.row("event_msg", type="task_complete", turn_id="t")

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

if auto or quota:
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
        errors = []
        def find(name):
            for _ in range(100):
                for page in browser.contexts[0].pages:
                    if page.url.endswith(name):
                        page.set_default_timeout(5000)
                        page.on("pageerror", lambda e: errors.append(str(e)))
                        return page
                # Lets Playwright hear about new windows.
                browser.contexts[0].pages[0].wait_for_timeout(100)
            raise AssertionError(f"no window shows {name}: {[p.url for p in browser.contexts[0].pages]}")
        page = find("tauri.localhost/")
        if scale:
            assert page.evaluate("window.devicePixelRatio") == 1.25
            print("WebView2 devicePixelRatio=1.25")
        print("test profile", profile)
        click = lambda sel: page.locator(sel).first.evaluate("el=>el.click()")
        wait = lambda sel: page.locator(sel).first.wait_for(state="attached")

        def overview(total):
            click('nav [title="用量概览"]')
            wait(f'[data-total="{total}"]')

        def check_live():
            """Rows must show up by themselves while Codex holds the log open."""
            spaces = page.locator(".spaces")
            shows = lambda text: spaces.get_by_text(text).first.wait_for(state="attached")
            row = lambda model: page.locator(".spaces tbody tr", has=page.get_by_text(model)).last
            assert page.locator("nav [aria-current]").get_attribute("title") == "实时监测"
            main = Codex("live-main", "gpt-live", "high")
            main.start()
            shows("gpt-live")
            assert "正在调用 00:" in spaces.inner_text(), spaces.inner_text()
            assert "思考强度 高" in row("gpt-live").inner_text()
            main.call(100)
            main.call(40)
            row("gpt-live").get_by_text("140", exact=True).wait_for(state="attached")
            assert row("gpt-live").locator("td").all_inner_texts()[1:] == ["40", "4%"]
            reviewer = Codex("live-review", "codex-auto-review", "low")
            reviewer.start()
            shows("codex-auto-review")
            assert "1个空间" in page.locator(".metric").first.inner_text().replace(" ", "")
            assert "2 个模型 · 2 个会话" in page.locator(".metric").first.inner_text()
            lost = Codex("live-lost", "gpt-lost", "low", minutes_ago=20)
            lost.start()
            shows("可能已中断 · 20 分钟没有新记录")
            # The minute can change here, so the last column may be a newer one.
            page.locator(".minutes [tabindex]", has=page.get_by_text("gpt-live")).last.focus()
            assert "gpt-live" in page.locator(".minutes [tabindex]:focus .tip").inner_text()
            if "--screenshots" in sys.argv:
                page.screenshot(path=shots/"live.png", full_page=True)
            # The overview follows once a turn ends. Only the second call has a baseline.
            overview(700)
            main.end()
            wait('[data-total="740"]')
            assert not page.locator(".banner").count()
            click('nav [title="实时监测"]')
            shows("刚刚结束")
            for log in Codex.logs:
                log.close()
            sessions.rename(home / "away")
            page.get_by_text("暂时读不到日志").wait_for(state="attached")
            assert "gpt-live" in spaces.inner_text()
            (home / "away").rename(sessions)
            page.get_by_text("暂时读不到日志").wait_for(state="detached")
            for log in Codex.logs:
                Path(log.name).unlink()
            spaces.get_by_text("gpt-live").wait_for(state="detached")
            print("live-ok")

        def check_settings(island):
            click('button[title="设置"]')
            dialog = page.locator("dialog:has(.preferences)")
            login = dialog.get_by_role("switch", name="开机自启")
            login.wait_for()
            page.wait_for_selector('.preferences input[aria-label="开机自启"]:enabled', state="attached")
            assert not login.is_checked()
            login.focus()
            page.keyboard.press("Space")
            page.wait_for_selector('.preferences input[aria-label="开机自启"]:checked', state="attached")
            assert (data / "AgentDesk Login.lnk").exists()
            login.evaluate("el=>el.click()")
            page.wait_for_selector('.preferences input[aria-label="开机自启"]:enabled:not(:checked)', state="attached")
            assert not (data / "AgentDesk Login.lnk").exists()
            for theme in ["dark", "light"]:
                dialog.get_by_label("外观").select_option(theme)
                wait(f'html[data-fd-theme="{theme}"]')
                assert dialog.evaluate("el=>el.scrollWidth<=el.clientWidth")
                if "--screenshots" in sys.argv:
                    page.wait_for_timeout(350)
                    dialog.screenshot(path=shots/f"settings-{theme}.png")
                if audit:
                    print(page.evaluate(Path(audit).read_text(encoding="utf8"))["summary"])
            dialog.get_by_label("收起时的大小").select_option("compact")
            island.wait_for_selector('#island[data-size=compact]', state="attached")
            dialog.get_by_label("背景不透明度").select_option("80")
            expect(island.locator("#island")).to_have_css("background-color", "rgba(0, 0, 0, 0.8)")
            dialog.get_by_label("本轮结束提示").select_option("10")
            wait('.preferences fieldset:enabled option[value="10"]:checked')
            dialog.get_by_label("空闲时显示今日用量").evaluate("el=>el.click()")
            wait('.preferences fieldset:enabled input[aria-label="空闲时显示今日用量"]:not(:checked)')
            page.keyboard.press("Escape")
            page.evaluate("window.dispatchEvent(new Event('open-settings'))")
            wait('.preferences option[value="10"]:checked')
            assert not dialog.get_by_label("空闲时显示今日用量").is_checked()
            dialog.get_by_text("恢复默认设置").evaluate("el=>el.click()")
            dialog.get_by_text("确认恢复").evaluate("el=>el.click()")
            island.wait_for_selector('#island[data-size=normal]', state="attached")
            assert dialog.get_by_label("空闲时显示今日用量").is_checked()
            page.keyboard.press("Escape")
            print("settings-ok")

        def check_island():
            """The floating island, in a window that this test never shows."""
            island = find("island.html")
            strip, card = island.locator("#strip"), island.locator("#card")
            says = lambda text: strip.filter(has_text=re.compile(text)).wait_for(state="attached")
            opened = lambda is_open: island.locator("#island.open").wait_for(
                state="attached" if is_open else "detached")
            hover = lambda on: island.mouse.move(400, 10 if on else 419)
            says("^今日1.90k$")
            check_settings(island)
            main = Codex("island-main", "gpt-live", "high", minutes_ago=2)
            main.start()
            main.ago = 0
            main.call(100)
            main.call(400)
            says(r"^Live500 ?02:0\d$")
            quick = Codex("island-quick", "gpt-quick", "low", project="Quick")
            quick.start()
            says(r"\+1$")
            hover(True)
            opened(True)
            row = card.locator(".row", has_text="gpt-live").all_inner_texts()[0].split("\n")
            assert row == ["gpt-live 高", "500", "0%", "40%"], row
            print(row, card.inner_text())
            hover(False)
            opened(False)
            card.locator("[aria-pressed]").evaluate("el=>el.click()")
            opened(True)
            island.reload()
            opened(True)
            card.locator("[aria-pressed]").evaluate("el=>el.click()")
            opened(False)
            # Only turns of a minute or more are worth a word when they end.
            quick.end()
            says(r"02:\d\d$")
            main.end()
            says(r"^Live本轮500用时02:\d\d$")
            says("^今日2.40k$")
            for log in (main, quick):
                log.file.close()
            sessions.rename(home / "away")
            says("读不到日志")
            (home / "away").rename(sessions)
            says("^今日2.40k$")
            for log in (main, quick):
                Path(log.file.name).unlink()
            with island.expect_event("close"):
                card.locator("button").last.evaluate("el=>el.click()")
            assert json.loads((data / "island.json").read_text())["shown"] is False
            click('button[title="设置"]')
            toggle = '.preferences input[aria-label="显示灵动岛"]'
            wait(toggle + ":not(:checked)")
            click(toggle)
            wait(toggle + ":checked")
            restored = find("island.html")
            restored.wait_for_selector("#island[data-size=normal]", state="attached")
            with restored.expect_event("close"):
                click(toggle)
            wait(toggle + ":not(:checked)")
            page.keyboard.press("Escape")
            print("island-ok")

        def check_quota():
            """What is left of the subscription, as far as official logs know."""
            island = find("island.html")
            strip, card = island.locator("#strip"), island.locator("#card .quota")
            limits = page.locator(".limits")
            now = int(time.time())
            five, week = now + 2 * 3600 + 330, now + 3 * 86400 + 330
            clock = lambda t: datetime.fromtimestamp(t).strftime("%H:%M")
            def says(text):
                strip.filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
            def shows(*rows):
                """One row per window: its name, what is left, its color and its reset."""
                for name, left, level, reset in rows:
                    row = limits.locator(f'.limit[data-level="{level}"]', has=page.get_by_text(name, exact=True))
                    text = ("" if left == "—" else "剩余 ") + left + ".*" + reset
                    row.filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
                assert limits.locator(".limit").count() == len(rows), limits.inner_text()
            def picture(name):
                if "--screenshots" in sys.argv:
                    page.wait_for_timeout(300)
                    page.screenshot(path=shots/f"quota-{name}.png")

            other = Codex("quota-other", "gpt-other", "low", provider="custom")
            other.start()
            other.call(10, (300, 99, five))
            page.locator(".spaces").get_by_text("gpt-other").wait_for(state="attached")
            says(r"^Live10 ?00:\d\d$")
            assert not limits.count() and not card.count(), "a third party's quota is not the subscription's"

            old = Codex("quota-old", "gpt-old", "low", minutes_ago=20)
            old.call(10, (300, 10, five), (10080, 40, week))
            shows(("5 小时", "90%", "ok", clock(five)), ("7 天", "60%", "ok", clock(week)))
            assert re.search(r"来自 Codex 日志 · 可能过时，更新于 \d\d:\d\d$", limits.locator(".between").inner_text())
            says("额度 60%$")
            assert "可能过时" in card.text_content()
            picture("stale")

            main = Codex("quota-main", "gpt-live", "high")
            main.start()
            main.call(100, (300, 25, five), (10080, 46, week))
            shows(("5 小时", "75%", "ok", "还有 2 小时 5 分"), ("7 天", "54%", "ok", "还有 3 天"))
            assert re.search(r"来自 Codex 日志 · 更新于 \d\d:\d\d$", limits.locator(".between").inner_text())
            says("额度 54%$")
            assert "可能过时" not in card.text_content()
            assert re.fullmatch(f"5 小时额度剩 75%.*{clock(five)}", card.locator(".limit").first.text_content())
            picture("normal")

            # The color goes by the number on the screen: 20.4 percent left reads 20%.
            main.call(100, (300, 79.6, five), (10080, 47, week))
            says(f"^5 小时额度只剩20%.*{clock(five)} 重置$")
            shows(("5 小时", "20%", "low", clock(five)), ("7 天", "53%", "ok", clock(week)))
            picture("low")
            # Known since before the page came up, so it is not news.
            island.reload()
            strip.locator(".gauge").wait_for(state="attached")
            for _ in range(10):
                assert "只剩" not in strip.inner_text(), "repeats itself: " + strip.inner_text()
                island.wait_for_timeout(150)
            says("额度 20%$")

            # Both get worse at once. The one that runs out first is worth the words.
            main.call(100, (300, 97, five), (10080, 88, week))
            says("^5 小时额度只剩3%")
            shows(("5 小时", "3%", "out", clock(five)), ("7 天", "12%", "low", clock(week)))
            picture("out")

            # Pro has no five hour window.
            main.call(100, (10080, 89, week))
            shows(("7 天", "11%", "low", clock(week)))
            says("额度 11%$")
            assert card.locator(".limit").count() == 1
            picture("weekly")

            soon = int(time.time()) + 6
            main.call(100, (300, 50, soon), (10080, 89, week))
            shows(("5 小时", "50%", "ok", clock(soon)), ("7 天", "11%", "low", clock(week)))
            shows(("5 小时", "—", "gone", f"已于 {clock(soon)} 重置"), ("7 天", "11%", "low", clock(week)))
            says("额度 11%$")
            assert card.locator(".limit").first.text_content() == "5 小时额度已重置待更新"
            picture("reset")
            for width in (1280, 770):
                page.set_viewport_size({"width": width, "height": 700})
                for theme in ("dark", "light"):
                    if page.get_attribute("html", "data-fd-theme") != theme:
                        click(".sideBottom button")
                    page.wait_for_timeout(380)
                    assert limits.evaluate("el=>el.scrollWidth<=el.clientWidth")
                    if audit:
                        print(page.evaluate(Path(audit).read_text(encoding="utf8"))["summary"])
                    picture(f"{theme}-{width}")
            assert not errors, errors
            print("quota-ok")

        def check_rollback():
            """A rolled back conversation counts in full and shows its evidence."""
            logs = []
            for file in (root / "fixtures/rolled-back").glob("*.jsonl"):
                logs.append(sessions / file.name)
                # The second log names a byte position in the first one.
                today = date.today().isoformat().encode()
                logs[-1].write_bytes(file.read_bytes().replace(b"2026-12-15", today))
            click('nav [title="用量概览"]')
            click('[aria-label="刷新"]')
            overview(2850)
            click('nav [title="事件明细"]')
            page.locator(".eventRow.item", has=page.get_by_text("300", exact=True)).evaluate("el=>el.click()")
            wait("dialog[open]")
            assert "00000000000a.jsonl · 第 4 行" in page.locator("dialog").inner_text()
            if "--screenshots" in sys.argv:
                page.screenshot(path=shots/"rollback.png")
            page.keyboard.press("Escape")
            for log in logs:
                log.unlink()
            print("rollback-ok")
        if quota:
            wait(".sub")
            check_quota()
            page.evaluate("document.title='agentdesk-smoke-ok'")
            process.wait(8)
            sys.exit()
        if auto:
            wait(".sub")
            check_live()
            check_island()
            check_rollback()
            page.reload()
            overview(700)
            assert "Codex 会话" in page.locator(".sub").inner_text()
            click("nav button:last-child")
            wait(".source")
            assert str(sessions) in page.locator(".source").inner_text()
            assert page.locator(".autoStart input").is_checked()
            page.reload()
            overview(700)
            click("nav button:last-child")
            wait(".source")
            assert "复用 1" in page.locator(".source").inner_text()
            click(".autoStart input")
            page.reload()
            wait('.live .empty')
            if "--screenshots" in sys.argv:
                page.screenshot(path=shots/"empty.png")
            overview(0)
            wait('.empty')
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
            wait('.live .empty')
            overview(0)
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
        overview(1088049)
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
            click('nav [title="实时监测"]')
            wait(".live .metrics")
            assert page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth")
            overview(1088049)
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
        overview(1088049)
        click(".notice button:nth-child(2)")
        wait(".eventRow .review")
        if "--screenshots" in sys.argv:
            page.screenshot(path=shots/"events.png")
        overview(1088049)
        wait(".notice")
        click(".notice button:nth-child(3)")
        wait(".file small")
        if "--screenshots" in sys.argv:
            page.screenshot(path=shots/"source.png")
        assert "完整副本" in page.locator(".file small").first.inner_text()
        overview(1088049)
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
    for log in Codex.logs:
        log.close()
    if process.poll() is None:
        process.terminate()
        process.wait(8)
    if profile.resolve().parent == scratch.resolve() and profile.name.startswith("ui-"):
        # WebView2 can keep files open, or add some, briefly after the window exits.
        for attempt in range(41):
            try:
                temp.cleanup()
                break
            except OSError:
                if attempt == 40:
                    raise
                time.sleep(0.25)
