"""Test empty state and isolated synthetic logs in a hidden WebView2 profile."""
from contextlib import contextmanager
import ctypes
from ctypes import wintypes
from datetime import date, datetime, timedelta
import json
import re
import tempfile
import os
import subprocess
import sys
import time
from pathlib import Path
from urllib.parse import parse_qs, urlsplit
from xml.etree import ElementTree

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
several = "--sessions" in sys.argv
both = "--claude" in sys.argv
progress = "--tasks" in sys.argv
older = "--older" in sys.argv
start = "--start" in sys.argv
# Two halves of one check, for running them side by side.
reminders = "--island" in sys.argv or "--notices" in sys.argv
# Never point automated UI tests at the developer's own logs.
home = profile / "mock codex"
settings["CODEX_HOME"] = str(home)
claude_home = profile / "mock claude"
settings["CLAUDE_CONFIG_DIR"] = str(claude_home)
claude_app = profile / "mock claude app"
settings["AGENTDESK_CLAUDE_APP"] = str(claude_app)
data = profile / "app"
data.mkdir()
sessions = home / "sessions"
projects = claude_home / "projects"
def write_session():
    sessions.mkdir(parents=True, exist_ok=True)
    fixture = (root / "fixtures/minimal/a.jsonl").read_text(encoding="utf8")
    # Keep the baseline in today's totals but out of the live window on morning runs.
    (sessions / "synthetic.jsonl").write_text(
        fixture.replace("2026-12-15T10:", f"{date.today()}T00:"), encoding="utf8"
    )

def write_long(name, seconds):
    """A session of 700 tokens that takes about that long to read, once."""
    # The live page reads all of today's logs, but leaves older ones alone.
    day = date.today() - timedelta(days=1)
    sessions.mkdir(parents=True, exist_ok=True)
    fixture = (root / "fixtures/minimal/a.jsonl").read_text(encoding="utf8").rstrip("\n") + "\n"
    fixture = fixture.replace("2026-12-15T10:", f"{day}T00:").replace('"A"', f'"{name}"')
    row = json.dumps({"type": "response_item", "payload": {"type": "message", "content": [0] * 1000}})
    last = json.dumps({"timestamp": f"{day}T00:03:00+08:00", "type": "response_item", "payload": {}})
    (sessions / f"{name}.jsonl").write_text(fixture + (row + "\n") * 12000 * seconds + last + "\n", encoding="utf8")

class Codex:
    """Writes a log the way Codex does: row by row through one open handle."""
    logs = []
    def __init__(self, name, model, effort, minutes_ago=0, project="Live", provider="openai", **header):
        self.file = open(sessions / f"{name}.jsonl", "x", encoding="utf8", newline="\n")
        self.logs.append(self.file)
        self.model, self.effort, self.ago, self.total = model, effort, minutes_ago, 0
        self.cwd = "D:\\Projects\\" + project
        self.opened = (datetime.now() - timedelta(minutes=minutes_ago)).strftime("%H:%M")
        header = {"originator": "Codex Desktop", **header}
        self.row("session_meta", id=name, cwd=self.cwd, model_provider=provider, **header)
    def row(self, kind, **payload):
        stamp = (datetime.now().astimezone() - timedelta(minutes=self.ago)).isoformat()
        self.file.write(json.dumps({"timestamp": stamp, "type": kind, "payload": payload}) + "\n")
        self.file.flush()
    def start(self):
        self.row("event_msg", type="task_started", turn_id="t", model_context_window=1000)
        self.row("turn_context", turn_id="t", cwd=self.cwd, model=self.model, effort=self.effort,
                 approval_policy="on-request")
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
    def item(self, kind, **fields):
        self.row("event_msg", type="item_completed", item={"type": kind, **fields})
    def wants(self, text):
        self.item("UserMessage", content=[{"type": "text", "text": text}])
    def says(self, text):
        self.item("AgentMessage", content=[{"type": "Text", "text": text}])
    def changes(self, *files):
        self.item("FileChange", status="completed", changes={file: {"type": "update"} for file in files})
    def ask(self):
        self.row("response_item", type="function_call", name="request_user_input_async",
                 call_id="question", arguments="{}")
        self.row("response_item", type="function_call_output", call_id="question", output='{"accepted": true}')
    def answer(self):
        self.row("event_msg", type="user_message", message="synthetic answer")
    def escalate(self, seconds_ago=0):
        """A call that needs approval. Codex does not log that it asks for it."""
        self.ago = seconds_ago / 60
        self.row("response_item", type="function_call", name="shell_command", call_id="command",
                 arguments='{"sandbox_permissions": "require_escalated"}')
        self.ago = 0
    def output(self):
        self.row("response_item", type="function_call_output", call_id="command", output="done")
    def end(self, failure=None):
        error = {"codex_error_info": failure, "message": "synthetic"} if failure else None
        self.row("event_msg", type="task_complete", turn_id="t", error=error)

class Claude:
    """Writes a log the way Claude Code does, and next to it which program has the session open."""
    opened = []
    def __init__(self, name, project="Live", model="claude-opus-5-6", minutes_ago=0, entrypoint="claude-desktop",
                 base="D:\\Projects"):
        cwd = f"{base}\\{project}"
        folder = projects / re.sub("[^A-Za-z0-9]", "-", cwd)
        folder.mkdir(parents=True, exist_ok=True)
        self.path = folder / f"{name}.jsonl"
        self.path.touch()
        self.name, self.model, self.ago, self.answers = name, model, minutes_ago, 0
        self.fields = {"sessionId": name, "cwd": cwd, "entrypoint": entrypoint, "gitBranch": "login"}
        self.since = datetime.fromtimestamp(self.path.stat().st_ctime).strftime("%H:%M")
        self.process = subprocess.Popen([sys.executable, "-c", "input()"], stdin=subprocess.PIPE,
                                        creationflags=subprocess.CREATE_NO_WINDOW)
        self.opened.append(self)
        self.does("busy")
    def does(self, status, waiting=None):
        times = [wintypes.FILETIME() for _ in range(4)]
        handle = wintypes.HANDLE(int(self.process._handle))
        assert ctypes.windll.kernel32.GetProcessTimes(handle, *map(ctypes.byref, times))
        born = times[0].dwHighDateTime << 32 | times[0].dwLowDateTime
        now = int(time.time() * 1000)
        entry = {"pid": self.process.pid, "sessionId": self.name, "procStart": str(born),
                 "startedAt": now - 3600_000, "status": status, "statusUpdatedAt": now, "waitingFor": waiting}
        file = claude_home / f"sessions/{self.process.pid}.json"
        file.parent.mkdir(exist_ok=True)
        file.write_text(json.dumps(entry), encoding="utf8")
    def row(self, kind, content, message={}, **fields):
        stamp = (datetime.now().astimezone() - timedelta(minutes=self.ago)).isoformat()
        row = {"type": kind, "timestamp": stamp, **self.fields, **fields,
               "message": {"role": kind, "content": content, **message}}
        with open(self.path, "a", encoding="utf8", newline="\n") as file:
            file.write(json.dumps(row) + "\n")
    def prompt(self, text="synthetic prompt"):
        self.row("user", text)
    def answer(self, tokens, stop="tool_use", tool=None, input={}, text="ok"):
        """A tenth of the input is new, two tenths go to the cache and the rest comes from it."""
        self.answers += 1
        usage = {"input_tokens": tokens // 10, "cache_creation_input_tokens": tokens // 5,
                 "cache_read_input_tokens": tokens - tokens // 10 - tokens // 5, "output_tokens": 10 if tokens else 0}
        block = {"type": "tool_use", "id": "call", "name": tool, "input": input} if tool else {"type": "text", "text": text}
        self.row("assistant", [block], {"id": f"{self.name}-{self.answers}", "model": self.model,
                 "stop_reason": stop, "usage": usage}, effort="max")
    def result(self):
        self.row("user", [{"type": "tool_result", "tool_use_id": "call", "content": "synthetic answer"}])
    def did(self, tool, **input):
        self.answer(0, tool=tool, input=input)
        self.result()
    def plan(self, *steps, **change):
        """The list of steps the way the desktop app has it kept: as a whole, then what changes."""
        stages = ["in_progress"] + ["pending"] * (len(steps) - 1)
        items = [{"content": text, "status": stage} for text, stage in zip(steps, stages)]
        self.did("mcp__ccd_turn__update_plan", **({"items": items} if steps else change))
    def fail(self, error, resets):
        self.row("assistant", [{"type": "text", "text": "API Error"}],
                 {"id": "x", "model": "<synthetic>", "stop_reason": "stop_sequence", "usage": {}},
                 isApiErrorMessage=True, error=error,
                 quotaLimits={"resetsAt": resets, "rateLimitType": "five_hour"})
    def quit(self):
        self.process.kill()
        self.process.wait()

def write_claude():
    """Three finished logs from yesterday, 985 tokens in all."""
    source = root / "fixtures/claude"
    yesterday = (date.today() - timedelta(days=1)).isoformat()
    for file in source.rglob("*.jsonl"):
        copy = projects / file.relative_to(source)
        copy.parent.mkdir(parents=True, exist_ok=True)
        copy.write_text(file.read_text(encoding="utf8").replace("2026-12-15", yesterday), encoding="utf8")

def write_plan(*samples, version=2):
    """What Claude's desktop app notes: how many minutes ago, then the percent used of five hours and of the week."""
    now = time.time()
    rows = [{"t": int((now - ago * 60) * 1000), "org": "synthetic", "u": {"fh": five, "sd": week}}
            for ago, five, week in samples]
    claude_app.mkdir(exist_ok=True)
    text = json.dumps({"version": version, "samples": rows})
    (claude_app / "plan-usage-history.json").write_text(text, encoding="utf8")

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

DAY = 24 * 60
def made(path, minutes_ago):
    """Give a file the age it would have. That is how the app knows when a session of Claude Code began."""
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateFileW.restype = ctypes.c_void_p
    at = ctypes.c_longlong(int((time.time() - minutes_ago * 60 + 11644473600) * 10**7))
    # FILE_WRITE_ATTRIBUTES, shared with everybody, OPEN_EXISTING
    file = ctypes.c_void_p(kernel.CreateFileW(str(path), 0x100, 7, None, 3, 0, None))
    try:
        if not kernel.SetFileTime(file, ctypes.byref(at), None, None):
            raise ctypes.WinError(ctypes.get_last_error())
    finally:
        kernel.CloseHandle(file)

def write_older():
    """What was left behind on other days. Nothing of it is open any more."""
    (profile / "work/Comet").mkdir(parents=True)
    comet = Claude("older-comet", "Comet", minutes_ago=DAY + 90, base=str(profile / "work"))
    comet.row("custom-title", "", customTitle="Synthetic title")
    comet.prompt("登录页加上错误提示")
    comet.plan("看代码", "secret-5967", "跑测试")
    comet.plan(advance=True)
    comet.did("Edit", file_path=f"{profile}\\work\\Comet\\src\\Login.tsx")
    comet.answer(100, text="登录页改了一半。")
    comet.ago = DAY
    comet.fail("usage_limit", int(time.time()) - 20 * 3600)
    atlas = Codex("older-atlas", "gpt-live", "high", minutes_ago=DAY + 2, project="Atlas")
    atlas.start()
    atlas.wants("导出改成 CSV")
    atlas.call(400)
    atlas.says("导出改好了。")
    atlas.end()
    nova = Claude("older-nova", "Nova", minutes_ago=3 * DAY)
    nova.prompt("改菜单")
    nova.answer(100)
    gone = Codex("older-gone", "gpt-live", "high", minutes_ago=7 * DAY + 1, project="Gone")
    gone.start()
    gone.call(100)
    gone.end()
    for session, begun in ((comet, DAY + 90), (nova, 3 * DAY + 90)):
        made(session.path, begun)
        session.quit()
        (claude_home / f"sessions/{session.process.pid}.json").unlink()
    def ended(file):
        stamp = json.loads(Path(file).read_text(encoding="utf8").splitlines()[-1])["timestamp"]
        return datetime.fromisoformat(stamp).timestamp()
    return comet, *map(ended, (comet.path, atlas.file.name, nova.path))

if start:
    write_long("first", 1)
elif auto or quota or several or both or progress or older or reminders:
    write_session()
else:
    write_week()
if both or progress or reminders:
    write_claude()
left_behind = write_older() if older else None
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
process = None
def launch():
    """Start the app and return where its web views can be reached."""
    global process
    port_file = data / "webview/EBWebView/DevToolsActivePort"
    port_file.unlink(missing_ok=True)
    process = subprocess.Popen(args, env=settings, creationflags=subprocess.CREATE_NO_WINDOW)
    for _ in range(120):
        if port_file.exists() and port_file.stat().st_size:
            break
        time.sleep(.1)
    return "http://127.0.0.1:" + port_file.read_text().splitlines()[0]
def notices():
    file = data / "notices.jsonl"
    return [json.loads(row) for row in file.read_text(encoding="utf8").splitlines()] if file.exists() else []
def toasts():
    """Every notification so far: its tag with its texts, or with None once taken back."""
    texts = lambda xml: [text.text for text in ElementTree.fromstring(xml).iter("text")]
    return [(row["tag"], texts(row["xml"]) if "xml" in row else None) for row in notices() if "tag" in row]
def jumps():
    """Everything that would have been opened or brought to the front so far."""
    return [row for row in notices() if "tag" not in row]
browser = None
@contextmanager
def showing():
    """A failed check also tells what was in the windows at that moment."""
    try:
        yield
    except Exception:
        for page in [page for context in (browser.contexts if browser else []) for page in context.pages]:
            try:
                shown = " ".join(page.locator("body").text_content(timeout=2000).split())
                print("in", page.url, page.evaluate("document.querySelector('#island')?.className"), shown[:3000])
            except Exception as gone:
                print("in", page.url, "nothing,", str(gone).splitlines()[0])
        raise
try:
    with sync_playwright() as pw, showing():
        browser = pw.chromium.connect_over_cdp(launch())
        errors = []
        def find(name, browser=browser):
            context = browser.contexts[0]
            for _ in range(100):
                for page in context.pages:
                    if page.url.endswith(name):
                        page.set_default_timeout(5000)
                        page.on("pageerror", lambda e: errors.append(str(e)))
                        return page
                # Lets Playwright hear about new windows.
                if context.pages:
                    context.pages[0].wait_for_timeout(100)
                else:
                    context.wait_for_event("page", timeout=10000)
            raise AssertionError(f"no window shows {name}: {[p.url for p in context.pages]}")
        page = find("tauri.localhost/")
        if scale:
            assert page.evaluate("window.devicePixelRatio") == 1.25
            print("WebView2 devicePixelRatio=1.25")
        print("test profile", profile)
        click = lambda sel: page.locator(sel).first.evaluate("el=>el.click()")
        wait = lambda sel: page.locator(sel).first.wait_for(state="attached")
        def soon(count):
            for _ in range(50):
                if count():
                    break
                page.wait_for_timeout(100)
        told, went = [], []
        def hears(*news):
            """Exactly these notifications were added, and nothing follows them."""
            told.extend(news)
            soon(lambda: len(toasts()) >= len(told))
            page.wait_for_timeout(1500)
            assert toasts() == told, (toasts(), told)
            # Windows starts an app for its link, and that is up to the user.
            assert not any("codex:" in row.get("xml", "") for row in notices()), notices()
        def goes(**where):
            went.append(where)
            soon(lambda: len(jumps()) >= len(went))
            assert jumps() == went, (jumps(), went)
        def picture(name, of=page, pause=400):
            if "--screenshots" in sys.argv:
                of.wait_for_timeout(pause)
                of.screenshot(path=shots/f"{name}.png")
        def hover(island, on):
            if on:
                # While it tells something by itself, the card waits.
                island.locator("#island.notice").wait_for(state="detached", timeout=10000)
            island.mouse.move(400, 10 if on else island.evaluate("innerHeight") - 1)
            island.locator("#island.open").wait_for(state="attached" if on else "detached")
        def looks(check, name, widths=(1280, 770)):
            """Nothing sticks out in either theme."""
            for theme in ("dark", "light"):
                if page.get_attribute("html", "data-fd-theme") != theme:
                    click(".sideBottom button")
                page.wait_for_timeout(380)
                for width in widths:
                    page.set_viewport_size({"width": width, "height": 700})
                    page.wait_for_timeout(120)
                    check(width)
                    if audit:
                        print(page.evaluate(Path(audit).read_text(encoding="utf8"))["summary"])
                    picture(f"{name}-{theme}-{width}", pause=0)
        # The field behind a row that the mouse is on reaches past the text on purpose, and does not count.
        fitting = """el=>{el.style.setProperty("--bleed","0px");const fits=el.scrollWidth<=el.clientWidth;
            el.style.removeProperty("--bleed");return fits}"""
        def fits(sel):
            def check(width):
                assert page.locator(sel).evaluate(fitting), (sel, width)
            return check
        def when(t, brief=False):
            """A time the way the app writes it. The island has no room for a date."""
            at = datetime.fromtimestamp(t)
            day = f"周{'一二三四五六日'[at.weekday()]}" if brief else f"{at.month} 月 {at.day} 日"
            return f"{at:%H:%M}" if at.date() == date.today() else f"{day} {at:%H:%M}"
        def footnote(tool):
            """The line below the tokens of a tool, which has what is left of the subscription."""
            return page.locator(f'.app[data-tool="{tool}"] .quota')
        def details(tool):
            """What the bubble of that line says, line by line."""
            return footnote(tool).locator(".tip > div").all_text_contents()
        def remains(tool, *rows, since=False):
            """The line names each window with what is left of it, and says since when if that was long ago.
            A row has these two, the color, which only a current value has, and what the bubble adds to them."""
            line = footnote(tool)
            brief = "".join(f"{name} {left}" for name, left, _, _ in rows)
            more = ""
            for name, left, level, rest in rows:
                known = "" if left == "已重置" else ("剩余 " if level else "上次剩余 ") + left
                if known and tool == "claude":
                    known += f"（已用 {100 - int(left[:-1])}%）"
                more += f"{name} {known}{rest}"
            text = f"^额度剩余{brief}{'截至 [^%]*' if since else ''}{more}更新于 "
            try:
                line.filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
            except Exception:
                raise AssertionError((text, page.locator(f'.app[data-tool="{tool}"]').text_content())) from None
            colors = line.locator("> span").evaluate_all("els=>els.map(el=>el.dataset.level||'')")
            assert colors[1:len(rows) + 1] == [level for _, _, level, _ in rows], colors
        def tokens_first(of, amounts, quota):
            """What is left comes below what was used, and it is much smaller."""
            above, below = (of.locator(sel).first.bounding_box() for sel in (amounts, quota))
            assert above["y"] + above["height"] <= below["y"], (above, below)
            sizes = [of.locator(sel).first.evaluate("""el=>Math.max(...[el,...el.querySelectorAll("*")]
                .map(e=>parseFloat(getComputedStyle(e).fontSize)))""") for sel in (amounts, quota)]
            return sizes[0] / sizes[1]
        def move(folder, to):
            """The app may just be reading in there."""
            for attempt in range(20):
                try:
                    return folder.rename(to)
                except PermissionError:
                    if attempt == 19:
                        raise
                    time.sleep(.1)

        def overview(total):
            click('nav [title="用量概览"]')
            wait(f'[data-total="{total}"]')

        def check_live():
            """Rows must show up by themselves while Codex holds the log open."""
            spaces = page.locator(".sessions")
            shows = lambda text: spaces.get_by_text(text).first.wait_for(state="attached")
            row = lambda model: page.locator(".sessions tbody tr", has=page.get_by_text(model)).last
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
            reviewer = Codex("live-review", "codex-auto-review", "low", parent_thread_id="live-main")
            reviewer.start()
            shows("codex-auto-review")
            assert spaces.locator("tbody").count() == 1, "a reviewer belongs to the session it works for"
            assert "子会话" in row("codex-auto-review").inner_text()
            card = page.locator(".app").inner_text()
            assert re.search("^Codex\n1 个正在调用\n今日\n.*\n近 5 分钟\n140\n.*\n暂无额度数据$", card, re.S), card
            lost = Codex("live-lost", "gpt-lost", "low", minutes_ago=20)
            lost.start()
            shows("可能已中断 · 20 分钟没有新记录")
            # The minute can change here, so the last column may be a newer one.
            page.locator(".minutes [tabindex]", has=page.get_by_text("gpt-live")).last.focus()
            tip = page.locator(".minutes [tabindex]:focus .tip")
            assert "gpt-live" in tip.inner_text()
            # A short model and its count should fit on one line even above a narrow bar.
            assert tip.locator("div", has_text="gpt-live").evaluate(
                "row => row.offsetHeight <= Math.ceil(parseFloat(getComputedStyle(row).lineHeight))"
            )
            if "--screenshots" in sys.argv:
                page.screenshot(path=shots/"live.png", full_page=True)
            # The overview follows each call while the turn still runs. The first one has no baseline.
            overview(740)
            main.call(30)
            # It scans no more than every 15 seconds.
            page.wait_for_selector('[data-total="770"]', state="attached", timeout=20000)
            main.end()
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
            expect(island.locator("#rim")).to_have_css("opacity", "0.8")
            dialog.get_by_label("提示停留时间").select_option("10")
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
            says = lambda text, wait=5000: strip.filter(has_text=re.compile(text)).wait_for(
                state="attached", timeout=wait)
            opened = lambda is_open: island.locator("#island.open").wait_for(
                state="attached" if is_open else "detached")
            hover = lambda on: island.mouse.move(400, 10 if on else island.evaluate("innerHeight") - 1)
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
            # Any other session is a small circle with its letter.
            says(r"^Live500 ?02:\d\dQ$")
            hover(True)
            opened(True)
            row = card.locator(".row", has_text="gpt-live").all_inner_texts()[0].split("\n")
            assert row == ["gpt-live 高", "500", "0%", "40%"], row
            print(row, card.inner_text())
            hover(False)
            opened(False)
            card.get_by_label("固定展开").evaluate("el=>el.click()")
            opened(True)
            island.reload()
            opened(True)
            card.get_by_label("固定展开").evaluate("el=>el.click()")
            opened(False)
            # Only turns of a minute or more are worth a word when they end.
            quick.end()
            says(r"02:\d\d$")
            main.end()
            # The island tells it for five seconds. The line keeps it until somebody has looked.
            for shows in ("attached", "detached"):
                island.locator("#island.notice").wait_for(state=shows, timeout=10000)
                says(r"^Live本轮500用时02:\d\d$")
            for on in (True, False):
                hover(on)
                opened(on)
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
                card.get_by_label("隐藏灵动岛").evaluate("el=>el.click()")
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
            """What is left of the subscription, as far as official logs know. It stays in the background."""
            island = find("island.html")
            strip, card = island.locator("#strip"), island.locator("#card .quota")
            line = footnote("codex")
            now = int(time.time())
            five, week = now + 2 * 3600 + 330, now + 3 * 86400 + 330
            def says(text):
                strip.filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
            shows = lambda *rows, **more: remains("codex", *rows, **more)
            tokens = r"^Live\d+ ?\d\d:\d\dL?$"
            def calm(text):
                """The card of the island has it. Its line is about tokens."""
                card.filter(has_text=re.compile(f"^额度剩余{text}$")).wait_for(state="attached")
                assert "额度" not in strip.text_content(), strip.text_content()
            other = Codex("quota-other", "gpt-other", "low", provider="custom")
            other.start()
            other.call(10, (300, 99, five))
            page.locator(".sessions").get_by_text("gpt-other").wait_for(state="attached")
            says(r"^Live10 ?00:\d\d$")
            assert line.inner_text() == "暂无额度数据", "a third party's quota is not the subscription's"
            assert "没有在 Codex 日志里读到额度记录" in details("codex")[0] and not card.count()

            clock = r"(\d+ 月 \d+ 日 )?\d\d:\d\d"
            until = lambda at: f"，{when(at)} 重置，还有 .*"
            old = Codex("quota-old", "gpt-old", "low", minutes_ago=25)
            old.call(10, (300, 10, five), (10080, 40, week))
            # Nothing of the subscription was used since, so the number still fits.
            shows(("5 小时", "90%", "ok", until(five)), ("7 天", "60%", "ok", until(week)))
            assert re.fullmatch(f"更新于 {clock}，之后本机没有新的调用", details("codex")[-1]), details("codex")
            calm("5 小时 90%7 天 60%")
            picture("quota-unused")
            # This call was, and does not say what is left.
            old.ago = 18
            old.call(10)
            shows(("5 小时", "90%", "ok", until(five)), ("7 天", "60%", "ok", until(week)), since=True)
            assert re.fullmatch(f"更新于 {clock}，之后又用过", details("codex")[-1]), details("codex")
            calm(r"5 小时 90%7 天 60%截至 (周. )?\d\d:\d\d")
            picture("quota-behind")

            main = Codex("quota-main", "gpt-live", "high")
            main.start()
            main.call(100, (300, 25, five), (10080, 46, week))
            shows(("5 小时", "75%", "ok", until(five)), ("7 天", "54%", "ok", until(week)))
            *windows, origin = details("codex")
            assert windows == [f"5 小时 剩余 75%，{when(five)} 重置，还有 2 小时 5 分",
                               f"7 天 剩余 54%，{when(week)} 重置，还有 3 天"], windows
            assert re.fullmatch(r"更新于 \d\d:\d\d，来自 Codex 日志", origin), origin
            calm("5 小时 75%7 天 54%")
            assert card.get_attribute("title").split("\n")[0] == windows[0], card.get_attribute("title")

            # The tokens come first in both windows. The rest waits until somebody asks for it.
            assert tokens_first(page, ".app .amounts", ".app .quota") >= 2
            hover(island, True)
            assert tokens_first(island, "#card footer", "#card .quotas") > 1
            picture("quota-card", island)
            hover(island, False)
            tip, box = line.locator(".tip"), line.bounding_box()
            assert not tip.is_visible()
            page.mouse.move(box["x"] + 40, box["y"] + box["height"] - 6)
            tip.wait_for(state="visible")
            picture("quota-normal")
            page.mouse.move(5, 5)
            tip.wait_for(state="hidden")
            page.keyboard.press("Tab")
            line.focus()
            tip.wait_for(state="visible")
            line.blur()
            tip.wait_for(state="hidden")

            # The color goes by the number on the screen: 20.4 percent left reads 20%.
            main.call(100, (300, 79.6, five), (10080, 47, week))
            says(f"^5 小时额度只剩20%{when(five, brief=True)} 重置$")
            shows(("5 小时", "20%", "low", until(five)), ("7 天", "53%", "ok", until(week)))
            picture("quota-low")
            # That was the warning. The line goes back to the tokens, however little is left.
            says(tokens)
            calm("5 小时 20%7 天 53%")
            # Known since before the page came up, so it is not news.
            island.reload()
            says(tokens)
            for _ in range(10):
                assert "额度" not in strip.inner_text(), "repeats itself: " + strip.inner_text()
                island.wait_for_timeout(150)

            # Both get worse at once. The one that runs out first is worth the words.
            main.call(100, (300, 97, five), (10080, 88, week))
            says("^5 小时额度只剩3%")
            shows(("5 小时", "3%", "out", until(five)), ("7 天", "12%", "low", until(week)))
            picture("quota-out")

            # Pro has no five hour window.
            main.call(100, (10080, 89, week))
            shows(("7 天", "11%", "low", until(week)))
            says(tokens)
            calm("7 天 11%")
            picture("quota-weekly")

            soon = int(time.time()) + 6
            main.call(100, (300, 50, soon), (10080, 89, week))
            shows(("5 小时", "50%", "ok", until(soon)), ("7 天", "11%", "low", until(week)))
            shows(("5 小时", "已重置", "", f"已于 {when(soon)} 重置，下次调用后更新"), ("7 天", "11%", "low", until(week)))
            calm("5 小时 已重置7 天 11%")
            picture("quota-reset")
            looks(fits(".app"), "quota")
            assert not errors, errors
            print("quota-ok")

        def check_sessions():
            """Which session needs the user: in both windows, in its details and in the notifications."""
            island = find("island.html")
            strip, card = island.locator("#strip"), island.locator("#card")
            tasks = card.locator("section")
            def says(text):
                strip.filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
            def press(part, wait=350):
                hover(island, True)
                island.wait_for_timeout(wait)
                box = part.bounding_box()
                island.mouse.click(box["x"] + 40, box["y"] + box["height"] / 2)
            rows = page.locator(".sessions tbody")
            doing = page.locator(".app .state")
            row = lambda session: rows.filter(has_text=session.model)
            def shows(session, text):
                row(session).filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)

            main = Codex("live-main", "gpt-main", "high", minutes_ago=2)
            main.start()
            main.ago = 0
            other = Codex("live-other", "gpt-other", "low")
            other.start()
            shows(main, "正在调用 02:")
            shows(other, "正在调用 00:")
            assert rows.count() == 2, "two sessions of one project"
            expect(doing).to_have_text("2 个正在调用")
            assert f"{main.opened} 开始" in row(main).inner_text()

            # Each change belongs to one of them and is told once.
            main.ask()
            shows(main, "等你回答 00:0")
            shows(other, "正在调用 00:")
            assert main.model in rows.first.inner_text(), "what needs the user comes first"
            expect(doing).to_have_text("1 个等你处理 · 1 个正在调用")
            filters = page.get_by_role("group", name="会话状态")
            for title, session in (("等你处理", main), ("正在调用", other)):
                choice = filters.get_by_role("button", name=title + " 1")
                choice.press("Enter")
                expect(choice).to_have_attribute("aria-pressed", "true")
                expect(rows).to_have_count(1)
                expect(rows.first).to_contain_text(session.model)
            filters.get_by_role("button", name="全部 2").press("Enter")
            expect(rows).to_have_count(2)
            hears(("live-main", ["Live · 等你回答", f"Codex · {main.opened} 开始的会话"]))
            says(r"^Live等你回答 00:\d\dL$")
            picture("island-asking", island)
            # One click leads there, and then the line has other things to say.
            island.mouse.click(400, 10)
            goes(open="codex://threads/live-main")
            hover(island, False)
            says(r"^Live000:\d\d$")
            island.reload()
            says(r"^Live000:\d\d$")
            main.answer()
            shows(main, "正在调用 02:")
            hears(("live-main", None))
            main.escalate(25)
            shows(main, "可能在等你批准 00:2")
            other.end("usage_limit_exceeded")
            shows(other, "刚刚失败 · 额度已用完")
            hears(("live-main", ["Live · 可能在等你批准", f"Codex · {main.opened} 开始的会话", "有一步操作迟迟没有结果"]),
                  ("live-other", ["Live · 本轮失败", f"Codex · {other.opened} 开始的会话", "额度已用完"]))
            says(r"^Live可能在等你批准 00:\d\d!$")
            hover(island, True)
            assert "2 个等你处理" in card.inner_text()
            first, second = tasks.all_inner_texts()
            assert main.opened + " 开始" in first and "可能在等你批准 00:" in first, first
            assert "失败 · 额度已用完" in second, second
            assert "交给" not in card.inner_text(), "there is nobody to hand it over to"
            picture("island-card", island)
            hover(island, False)
            # Whoever opens the card has seen what failed. What waits goes on waiting.
            says(r"^Live可能在等你批准 00:\d\d$")
            looks(fits(".sessions"), "sessions")

            # The details say what a state is based on.
            row(main).locator("button").evaluate("el=>el.click()")
            dialog = page.locator("dialog[open]")
            dialog.wait_for()
            details = dialog.inner_text()
            for part in ("可能在等你批准", "Codex 不记录批准请求", "Codex 桌面版", "live-main", main.cwd,
                         str(sessions / "live-main.jsonl")):
                assert part in details, (part, details)
            picture("sessions-details")
            back = dialog.get_by_text("回到会话")
            (data / "closed").touch()
            back.evaluate("el=>el.click()")
            shut = dialog.get_by_text("没有跳转：Codex 还没打开，先手动打开它。", exact=True)
            shut.wait_for()
            picture("sessions-shut")
            assert jumps() == went, (jumps(), went)
            (data / "closed").unlink()
            back.evaluate("el=>el.click()")
            goes(open="codex://threads/live-main")
            shut.wait_for(state="detached")
            page.keyboard.press("Escape")

            # Nothing opens unless it is certain what. Then the details say why.
            terminal = Codex("live-terminal", "gpt-terminal", "low", project="Terminal", originator="codex_cli_rs")
            terminal.start()
            terminal.file.close()
            shows(terminal, "正在调用 00:")
            row(terminal).locator("button").evaluate("el=>el.click()")
            assert "命令行" in dialog.inner_text()
            back.evaluate("el=>el.click()")
            dialog.get_by_text("可能已经关闭").wait_for()
            picture("sessions-closed")
            page.keyboard.press("Escape")
            editor = Codex("live-editor", "gpt-editor", "low", project="Editor", originator="codex_vscode")
            editor.start()
            shows(editor, "正在调用 00:")
            row(editor).locator("button").evaluate("el=>el.click()")
            assert "编辑器" in dialog.inner_text() and not back.count()
            page.keyboard.press("Escape")
            assert jumps() == went, (jumps(), went)

            # The card has room for five, and each of them is a way to its session.
            fifth = Codex("live-fifth", "gpt-fifth", "low", project="Fifth")
            fifth.start()
            fifth.call(100, (300, 25, int(time.time()) + 7200), (10080, 46, int(time.time()) + 3 * 86400))
            sixth = Codex("live-sixth", "gpt-sixth", "low", project="Sixth")
            sixth.start()
            sixth.end()
            card.get_by_text("还有 1 个会话").wait_for(state="attached")
            assert tasks.count() == 5 and "gpt-sixth" not in card.inner_text()
            card.locator(".quota").wait_for(state="attached")
            height, room = card.evaluate("el=>[el.scrollHeight, innerHeight - 8]")
            assert height <= room, (height, room)
            hover(island, True)
            picture("island-full", island)
            press(tasks.filter(has_text="gpt-editor"))
            goes(open="main")
            assert "没有跳转：编辑器里的会话还不能直接跳转" in dialog.inner_text()
            page.keyboard.press("Escape")
            hover(island, False)
            press(card.locator(".summary"), 1100)
            goes(open="main")
            assert not dialog.count()
            hover(island, False)
            says("^Live可能在等你批准")
            # The card opens under the pointer of whoever is about to click on the line.
            press(card.locator(".summary"))
            goes(open="codex://threads/live-main")
            hover(island, False)
            says(r"^Terminal000:\d\dEF$")
            (data / "closed").touch()
            press(tasks.filter(has_text=main.model))
            goes(open="main")
            shut.wait_for()
            page.keyboard.press("Escape")
            (data / "closed").unlink()
            hover(island, False)

            row(main).locator("button").evaluate("el=>el.click()")
            dialog.get_by_text("查看用量事件").evaluate("el=>el.click()")
            page.locator(".chips", has_text="live-main").wait_for()
            click(".chips .link")
            click('nav [title="实时监测"]')

            # What Codex calls a session comes from the conversation, so it stays out until asked for.
            name = {"id": "live-main", "thread_name": "Synthetic name"}
            (home / "session_index.jsonl").write_text(json.dumps(name) + "\n", encoding="utf8")
            page.wait_for_timeout(1500)
            assert "Synthetic name" not in page.locator("body").inner_text() + card.text_content()
            click('button[title="设置"]')
            preferences = page.locator(".preferences")
            preferences.get_by_label("显示会话名称").evaluate("el=>el.click()")
            shows(main, "Synthetic name")
            card.get_by_text("Synthetic name").wait_for(state="attached")
            preferences.get_by_label("提示音").select_option("mail")
            preferences.get_by_text("发送测试通知").evaluate("el=>el.click()")
            hears(("test", ["AgentDesk 通知测试", "能看到这条，说明通知可以正常弹出。"]))
            assert "Notification.Mail" in (data / "notices.jsonl").read_text(encoding="utf8").splitlines()[-1]
            if "--screenshots" in sys.argv:
                preferences.get_by_label("提示音").scroll_into_view_if_needed()
                picture("sessions-settings")
            moon = card.get_by_label("免打扰")
            expect(moon).to_have_attribute("aria-pressed", "false")
            moon.evaluate("el=>el.click()")
            expect(moon).to_have_attribute("aria-pressed", "true")
            preferences.get_by_text(re.compile(r"\d\d:\d\d 自动关闭")).wait_for()
            main.output()
            main.ask()
            shows(main, "等你回答 00:0")
            hears(("live-main", None))
            says("^Live等你回答")
            preferences.get_by_label("免打扰").select_option("off")
            expect(moon).to_have_attribute("aria-pressed", "false")
            page.keyboard.press("Escape")
            main.answer()
            shows(main, "正在调用 02:")
            main.ask()
            hears(("live-main", ["Live · 等你回答", "Codex · Synthetic name"]))

            # What has been told stays told after a restart.
            page.evaluate("document.title='agentdesk-smoke-ok'")
            process.wait(8)
            again = find("tauri.localhost/", pw.chromium.connect_over_cdp(launch()))
            again.locator(".sessions tbody", has_text="等你回答").wait_for(state="attached", timeout=15000)
            again.wait_for_timeout(3000)
            assert toasts() == told, (toasts(), told)
            assert not errors, errors
            print("sessions-ok")
            again.evaluate("document.title='agentdesk-smoke-ok'")
            process.wait(8)

        def check_claude():
            """Two tools side by side: what each of them has left and uses, and which of them a session belongs to."""
            island = find("island.html")
            strip, card = island.locator("#strip"), island.locator("#card")
            rows = page.locator(".sessions tbody")
            row = lambda session: rows.filter(has_text=session.model)
            dialog = page.locator("dialog[open]")
            def says(text):
                strip.filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
            def shows(session, text):
                row(session).filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
            app = lambda tool: page.locator(f'.app[data-tool="{tool}"]')
            wide = lambda sel: all(el.evaluate(fitting) for el in page.locator(sel).all())
            def dot(part):
                """The color of a model, and the tool that it stands for: orange for Claude, blue for Codex."""
                color = part.locator("i").first.evaluate("el=>getComputedStyle(el).backgroundColor")
                red, _, blue = map(int, re.findall(r"\d+", color))
                return color, "claude" if red > blue else "codex"
            def even(width):
                """The two cards line up, and nothing sticks out, not even the bubbles."""
                assert page.locator(".activity .spark").evaluate_all(
                    "plots=>plots.every(p=>p.clientWidth===p.parentElement.clientWidth)"), width
                for part in (".app", ".app .amounts", ".app .quota"):
                    boxes = [el.bounding_box() for el in page.locator(part).all()]
                    for side in ("y", "height"):
                        assert len({round(box[side]) for box in boxes}) == 1, (part, width, boxes)
                assert tokens_first(page, ".app .amounts", ".app .quota") >= 1.6, width
                for tool in ("claude", "codex"):
                    footnote(tool).focus()
                    around, tip = (part.bounding_box() for part in (app(tool), footnote(tool).locator(".tip")))
                    assert tip and around["x"] <= tip["x"], (tool, width, around, tip)
                    assert tip["x"] + tip["width"] <= around["x"] + around["width"], (tool, width, around, tip)
                for part in ("html", ".app", ".sessions", ".calls"):
                    assert wide(part), (part, width)
                footnote("codex").blur()
            assert page.locator(".sub .connection").inner_text() == "Claude Code、Codex"
            app("codex").wait_for()
            assert page.locator(".app h2").all_inner_texts() == ["Claude Code", "Codex"]
            for tool in ("claude", "codex"):
                assert re.search("没有.*调用\n今日\n.*\n暂无额度数据$", app(tool).inner_text(), re.S), app(tool).inner_text()
            assert "右键点一次它在任务栏右下角的图标（可能收在「^」里）" in details("claude")[0], details("claude")
            says("^今日1.90k$")
            limits = lambda tool: card.locator(f'.quota[data-tool="{tool}"]')
            def calm(tool, text):
                """The card of the island has it. Its line is about tokens."""
                name = tool.capitalize()
                limits(tool).filter(has_text=re.compile(f"^{name} 额度剩余{text}$")).wait_for(state="attached", timeout=10000)
                assert "额度" not in strip.text_content(), strip.text_content()

            # Claude's desktop app notes percentages only. A week that started over twice at the same time
            # tells when it does so next.
            now = int(time.time())
            def falls(at):
                ago = (now - at) / 60
                return [(ago + days * 1440 + m, 0, used) for days in (14, 7) for m, used in ((5, 80), (-5, 1))]
            monday = (now // 3600 - 24) * 3600
            # Older than all logs, so something was used since. A right click on its icon makes the app look again.
            write_plan(*falls(monday), (72 * 60, 30, 40))
            remains("claude", ("5 小时", "已重置", "", "已重置，等 Claude 更新"),
                    ("7 天", "已重置", "", f"已于约 {when(monday)} 重置，等 Claude 更新"), since=True)
            assert re.search(r"截至 周. \d\d:\d\d$", app("claude").inner_text()), app("claude").inner_text()
            clock, refresh = r"(\d+ 月 \d+ 日 )?\d\d:\d\d", "右键点 Claude 托盘图标刷新"
            def based(note, hint=refresh):
                *_, first, second = details("claude")
                assert re.fullmatch(f"更新于 {clock}，{note}", first) and second == hint, (first, second)
            based("之后又用过")
            assert "暂无额度数据" in app("codex").inner_text()
            looks(even, "claude-old", (1280, 1101, 1001, 901, 770))
            # Yesterday's logs end at five past two in the morning, UTC. Nothing came after this one.
            last = datetime.fromisoformat(f"{date.today() - timedelta(days=1)}T02:06:00+00:00").timestamp()
            write_plan(((now - last) / 60, 30, 40))
            footnote("claude").filter(has_text="之后本机没有新的调用").wait_for(state="attached")
            based("之后本机没有新的调用")
            monday += 4 * 86400
            write_plan(*falls(monday), (1, 0, 40))
            week = ("7 天", "60%", "ok", f"，约 {when(monday)} 重置，还有 .*")
            remains("claude", ("5 小时", "100%", "ok", "，首次发送消息后开始计时"), week)
            based("来自 Claude 桌面版", "使用重置卡后，" + refresh)
            calm("claude", "5 小时 100%7 天 60%")
            says("^今日1.90k$")

            codex = Codex("live-codex", "gpt-live", "high")
            codex.start()
            codex.call(100)
            codex.call(40, (300, 25, now + 7200), (10080, 46, now + 3 * 86400))
            claude = Claude("live-claude", minutes_ago=2)
            claude.prompt()
            claude.ago = 0
            # The five hours count from the ten minutes in which the first answer came.
            if time.time() % 600 > 590:
                page.wait_for_timeout(11000)
            ends = int(time.time()) // 600 * 600 + 5 * 3600
            claude.answer(200)
            shows(codex, f"{codex.opened} 开始.*正在调用 00:")
            shows(claude, f"{claude.since} 开始.*正在调用 02:")
            assert "思考强度 最高" in row(claude).inner_text()
            # Its app is behind from now on. That it is so by a few minutes is not worth a word on the page.
            remains("claude", ("5 小时", "100%", "", ""), ("7 天", "60%", "", ""))
            based("之后又用过")
            left = ("5 小时", "75%", "ok", f"，{when(now + 7200)} 重置，还有 .*"), \
                   ("7 天", "54%", "ok", f"，{when(now + 3 * 86400)} 重置，还有 .*")
            remains("codex", *left)
            calm("claude", "5 小时 100%7 天 60%")
            calm("codex", "5 小时 75%7 天 54%")
            says(r"^Live(Claude210|Codex140)\d\d:\d\dL$")
            for session, tool, tokens in ((claude, "claude", 210), (codex, "codex", 140)):
                assert f"近 5 分钟\n{tokens}\n" in app(tool).inner_text(), app(tool).inner_text()
                expect(app(tool).locator(".state")).to_have_text("1 个正在调用")
                call = page.locator(".calls tbody tr", has_text=session.model).first
                for part in (app(tool), row(session), call):
                    assert part.locator(".mark").get_attribute("data-tool") == tool, part.inner_text()
                color = dot(page.locator(".legend span", has_text=session.model))
                assert color[1] == tool and dot(call) == color, (color, dot(call))

            # Claude's quota warns like that of Codex, and says that it worked out the time.
            write_plan(*falls(monday), (0, 40, 41))
            week = ("7 天", "59%", "ok", f"，约 {when(monday)} 重置，还有 .*")
            sure = f"，约 {when(ends)} 重置，还有 .*"
            remains("claude", ("5 小时", "60%", "ok", sure), week)
            write_plan(*falls(monday), (0, 82, 41))
            says(f"^Claude 5 小时额度只剩18%约 {when(ends, brief=True)} 重置$")
            picture("claude-low", island)
            remains("claude", ("5 小时", "18%", "low", sure), week)
            remains("codex", *left)
            hears(("quota-claude", ["Claude 5 小时额度只剩 18%", f"约 {when(ends)} 重置"]))
            looks(even, "claude-live", (1280, 1101, 1001, 901, 770))
            # Something was used before that answer, so it was not the first one: Claude also runs elsewhere.
            before = (time.time() - ends) / 60 + 300
            write_plan(*falls(monday), (before + 25, 40, 41))
            old_week = ("7 天", "59%", "", "")
            remains("claude", ("5 小时", "60%", "", ""), old_week, since=True)
            based("之后又用过")
            looks(even, "claude-behind", (1280, 1001, 770))
            # What was noted for the five hours before says nothing about these.
            write_plan(*falls(monday), (before + 310, 40, 41))
            remains("claude", ("5 小时", "已重置", "", f"约 {when(ends)} 重置，等 Claude 更新"), old_week, since=True)
            # A form that it does not know tells nothing, and that is what it says.
            write_plan((0, 82, 41), version=3)
            app("claude").get_by_text("暂无额度数据").wait_for(state="attached")
            remains("codex", *left)
            write_plan(*falls(monday), (0, 40, 41))
            remains("claude", ("5 小时", "60%", "ok", sure), week)

            # Claude Code says itself that it waits. Its app has no link to a session, so its window has to do.
            claude.does("waiting", "permission prompt")
            shows(claude, "等你批准 00:0")
            assert "可能" not in row(claude).inner_text()
            hears((claude.name, ["Live · 等你批准", f"Claude Code · {claude.since} 开始的会话"]))
            says(r"^LiveClaude等你批准 00:\d\dL$")
            picture("claude-strip", island)
            hover(island, True)
            assert f"Claude · {claude.since} 开始" in card.inner_text(), card.inner_text()
            assert f"Codex · {codex.opened} 开始" in card.inner_text()
            calm("claude", "5 小时 60%7 天 59%")
            calm("codex", "5 小时 75%7 天 54%")
            assert limits("claude").get_attribute("title").startswith(
                f"5 小时 剩余 60%（已用 40%），约 {when(ends)} 重置，还有 "), limits("claude").get_attribute("title")
            picture("claude-card", island)
            hover(island, False)
            row(claude).locator("button").evaluate("el=>el.click()")
            for part in ("Claude Code 写明它从", "起在等你批准", "Claude 桌面版", claude.name, str(claude.path)):
                assert part in dialog.inner_text(), (part, dialog.inner_text())
            picture("claude-details")
            back = dialog.get_by_text("切换到 Claude", exact=True)
            (data / "closed").touch()
            back.evaluate("el=>el.click()")
            dialog.get_by_text("没有跳转：Claude 还没打开，先手动打开它。", exact=True).wait_for()
            assert jumps() == went, (jumps(), went)
            (data / "closed").unlink()
            back.evaluate("el=>el.click()")
            goes(front="Claude")
            page.keyboard.press("Escape")
            island.mouse.click(400, 10)
            goes(front="Claude")
            hover(island, False)
            says(r"^LiveCodex140\d\d:\d\d$")

            claude.does("busy")
            shows(claude, "正在调用 02:")
            hears((claude.name, None))
            claude.answer(100, tool="AskUserQuestion")
            shows(claude, "等你回答 00:0")
            hears((claude.name, ["Live · 等你回答", f"Claude Code · {claude.since} 开始的会话"]))
            claude.result()
            shows(claude, "正在调用 02:")
            hears((claude.name, None))
            resets = ends - 1200
            claude.fail("usage_limit", resets)
            shows(claude, f"刚刚失败 · 额度已用完，{when(resets)} 重置")
            hears((claude.name, ["Live · 本轮失败", f"Claude Code · {claude.since} 开始的会话",
                                 f"额度已用完，{when(resets)} 重置"]))
            # Now the time comes from Claude itself.
            write_plan(*falls(monday), (0, 100, 45))
            week = ("7 天", "55%", "ok", f"，约 {when(monday)} 重置，还有 .*")
            remains("claude", ("5 小时", "0%", "out", f"，{when(resets)} 重置，还有 .*"), week)
            hears(("quota-claude", ["Claude 5 小时额度只剩 0%", f"{when(resets)} 重置"]))

            # A program that is gone cannot go on, however short the silence.
            terminal = Claude("live-terminal", "Terminal", "claude-haiku-5-5", entrypoint="cli")
            terminal.prompt()
            terminal.answer(50)
            shows(terminal, "正在调用 00:")
            terminal.quit()
            shows(terminal, "刚刚中断")
            row(terminal).locator("button").evaluate("el=>el.click()")
            assert "Claude Code 命令行" in dialog.inner_text()
            dialog.get_by_text("回到会话").evaluate("el=>el.click()")
            dialog.get_by_text("没有找到运行它的程序").wait_for()
            page.keyboard.press("Escape")
            hears()
            assert jumps() == went, (jumps(), went)

            # What a session is called comes from the conversation, so it stays out until asked for.
            claude.row("custom-title", "", customTitle="Synthetic title")
            page.wait_for_timeout(1500)
            assert "Synthetic title" not in page.locator("body").inner_text() + card.text_content()
            click('button[title="设置"]')
            page.locator(".preferences").get_by_label("显示会话名称").evaluate("el=>el.click()")
            shows(claude, "Synthetic title")
            page.keyboard.press("Escape")

            # The card of the island has room for five sessions and for both quotas, however old they are.
            first = resets - 5 * 3600
            write_plan(*falls(monday), ((time.time() - first - 30) / 60, 100, 45))
            crowd = [Codex(f"live-crowd-{n}", f"gpt-crowd-{n}", "low", project=f"Crowd{n}") for n in range(4)]
            for log in crowd:
                log.start()
            card.get_by_text(re.compile("还有 . 个会话")).wait_for(state="attached")
            limits("claude").filter(has_text="截至").wait_for(state="attached")
            height, room = card.evaluate("el=>[el.scrollHeight, innerHeight - 8]")
            assert height <= room and card.evaluate("el=>el.scrollWidth<=el.clientWidth"), (height, room)
            hover(island, True)
            picture("claude-full", island)
            hover(island, False)
            for log in crowd:
                log.file.close()
                Path(log.file.name).unlink()
            rows.filter(has_text="gpt-crowd").first.wait_for(state="detached")
            write_plan(*falls(monday), (0, 100, 45))

            # Nobody at work: the line has what was used today, even with nothing left.
            codex.end()
            shows(codex, "刚刚结束")
            hover(island, True)
            hover(island, False)
            says("^今日2.42k$")
            calm("claude", "5 小时 0%7 天 55%")
            picture("claude-idle", island)

            # A reset card clears both counters. The tray can show the old values
            # until the desktop app writes its next sample.
            write_plan(*falls(monday), (10, 18, 90))
            remains("claude", ("5 小时", "82%", "", ""), ("7 天", "10%", "", ""))
            calm("claude", "5 小时 82%7 天 10%")
            write_plan(*falls(monday), (10, 18, 90), (0, 0, 0))
            remains("claude", ("5 小时", "100%", "ok", "，首次发送消息后开始计时"),
                    ("7 天", "100%", "ok", f"，约 {when(monday)} 重置，还有 .*"))
            calm("claude", "5 小时 100%7 天 100%")
            looks(even, "claude-reset", (1280, 901, 770))

            # Codex: 700 before and 40 now. Claude Code: 985 before, then 210, 110 and 60.
            tool = lambda name: page.locator(".sub").get_by_role("button", name=name, exact=True).evaluate("el=>el.click()")
            click('nav [title="用量概览"]')
            click('[aria-label="刷新"]')
            wait('[data-total="2105"]')
            page.set_viewport_size({"width": 1280, "height": 900})
            parts = page.locator(".split button")
            assert [" ".join(part.split()) for part in parts.all_inner_texts()] == [
                "Claude Code 64.8% 1,365 输入 1,205 输出 160", "Codex 35.2% 740 输入 640 输出 100"], parts.all_inner_texts()
            models = page.locator(".modelList button")
            assert len({dot(model) for model in models.all()}) == models.count() == 4
            for model in models.all():
                assert dot(model)[1] == ("claude" if "claude" in model.inner_text() else "codex"), model.inner_text()
            # The daily chart draws each of them on its own, as lines and as bars. Only Claude was used yesterday.
            trend = page.locator(".trend")
            def drawn(tools, parts, values):
                """The colors on the canvas, orange for Claude and blue for Codex, then the legend and the last two days."""
                page.wait_for_function("""want=>{
                    const el=document.querySelector(".trend canvas"), seen=new Set();
                    const {data}=el.getContext("2d").getImageData(0,0,el.width,el.height);
                    for(let i=0;i<data.length;i+=4)
                        if(data[i+3]>250&&Math.abs(data[i]-data[i+2])>60) seen.add(data[i]>data[i+2]?"claude":"codex");
                    return [...seen].sort().join()===want}""", arg=tools, timeout=5000)
                assert trend.locator(".legend span").all_inner_texts() == parts, trend.locator(".legend").inner_text()
                numbers = page.evaluate("""()=>echarts.getInstanceByDom(document.querySelector(".trend .canvas"))
                    .getOption().series.map(s=>s.data.slice(-2).map(d=>d.value))""")
                assert numbers == values, numbers
            kind = lambda name: trend.locator(f'.chartMode button:{name}-child').evaluate("el=>el.click()")
            apart = ["Claude Code", "Codex"], [[985, 380], [0, 740]]
            drawn("claude,codex", *apart)
            def marked(*values):
                """The points that have their number beside them."""
                page.wait_for_function("""want=>echarts.getInstanceByDom(document.querySelector(".trend .canvas")).getOption()
                    .series.flatMap(s=>s.data.filter(d=>d.label.show).map(d=>d.value)).join()===want""",
                    arg=",".join(map(str, values)), timeout=5000)
            # Each line has its number at its highest day.
            marked(985, 740)
            period = lambda n: page.locator(".controls .fd-segmented input").nth(n).evaluate("el=>el.click()")
            period(2)
            trend.locator(".hit button").nth(29).wait_for(state="attached")
            marked(985, 740)
            period(1)
            trend.locator(".hit button").nth(7).wait_for(state="detached")
            marked(985, 740)
            said = trend.locator(".hit button").last.get_attribute("aria-label")
            assert said.startswith(f"{date.today()} 用量 1,120，Claude Code 380，Codex 740，输入 "), said
            kind("last")
            drawn("claude,codex", *apart)
            picture("claude-bars")
            kind("first")
            assert page.locator(".sub .tabs button").all_inner_texts() == ["全部", "Claude Code", "Codex"]
            assert page.locator(".sourceInfo").inner_text().split() == ["Claude", "5", "份", "Codex", "2", "份"], \
                page.locator(".sourceInfo").inner_text()
            pages = {"用量概览": "claude-overview", "事件明细": "claude-events", "数据源": "claude-sources"}
            def tidy(width):
                assert page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"), width
                # The switch may take a line of its own, but nothing covers it.
                left, right = (page.locator(sel).bounding_box() for sel in (".sub", ".controls"))
                apart = left["x"] + left["width"] <= right["x"] or left["y"] >= right["y"] + right["height"]
                inside = page.locator(".sub").evaluate("el=>[...el.children].every((c)=>c.getBoundingClientRect().right<=el.getBoundingClientRect().right+1)")
                assert apart and inside, (width, left, right, inside)
            for title, name in pages.items():
                click(f'nav [title="{title}"]')
                wait(".sub .tabs")
                looks(tidy, name, (1280, 1101, 1001, 901, 770))
            page.set_viewport_size({"width": 1280, "height": 900})
            click('nav [title="用量概览"]')
            tool("Claude Code")
            wait('[data-total="1365"]')
            # Alone, too, its models keep the color that means Claude.
            assert not parts.count() and {dot(model)[1] for model in models.all()} == {"claude"}
            drawn("claude", ["总用量"], [[985, 380]])
            kind("last")
            drawn("claude", ["输入", "输出"], [[855, 350], [130, 30]])
            kind("first")
            tool("全部")
            wait('[data-total="2105"]')
            parts.nth(1).evaluate("el=>el.click()")
            wait('[data-total="740"]')
            assert {dot(model)[1] for model in models.all()} == {"codex"}
            drawn("codex", ["总用量"], [[0, 740]])
            expect(page.locator(".sub .tabs [aria-pressed=true]")).to_have_text("Codex")
            tool("全部")
            wait('[data-total="2105"]')
            click('.ranking .tabs button:last-child')
            assert page.locator(".rankRow.item .rankName").all_inner_texts() == ["01\nClaude Code", "02\nCodex"], \
                page.locator(".rankRow.item .rankName").all_inner_texts()
            click(".rankRow.item")
            wait('[data-total="1365"]')
            expect(page.locator(".sub .tabs [aria-pressed=true]")).to_have_text("Claude Code")

            # Both count in their own way, and the evidence says how.
            click('nav [title="事件明细"]')
            page.locator(".eventRow.item", has=page.get_by_text("210", exact=True)).evaluate("el=>el.click()")
            evidence = dialog.inner_text()
            for part in ("每次回答的用量", "Claude Code", "缓存写入", "最高（max）", "live-claude.jsonl"):
                assert part in evidence, (part, evidence)
            assert "基线" not in evidence and "累计" not in evidence, evidence
            assert [t.split() for t in dialog.locator("tbody tr").all_inner_texts()] == [
                ["输入", "200"], ["输出", "10"], ["缓存输入", "140"], ["缓存写入", "40"], ["推理输出", "—"]], \
                dialog.locator("tbody").inner_text()
            picture("claude-evidence")
            page.keyboard.press("Escape")
            tool("全部")
            of = lambda tool: page.locator(".eventRow.item", has=page.locator(f'.mark[data-tool="{tool}"]'), has_text="Live")
            of("codex").first.evaluate("el=>el.click()")
            assert of("claude").count()
            assert "基线" in dialog.inner_text() and "Codex" in dialog.inner_text()
            page.keyboard.press("Escape")

            # One of them can be away without taking the other along.
            click('nav [title="数据源"]')
            source = page.locator(".source")
            for part in (str(sessions), str(projects), "Codex · 2 份文件", "Claude Code · 5 份文件", "相邻累计值之差",
                         "每次回答", str(claude_app / "plan-usage-history.json"), "会话日志里的额度记录",
                         "右键点它在任务栏右下角的图标"):
                assert part in source.inner_text(), (part, source.inner_text())
            for log in Codex.logs:
                log.close()
            move(sessions, home / "away")
            click('[aria-label="刷新"]')
            alert = page.locator('[role="alert"]')
            alert.filter(has_text="读不到 Codex 的日志").wait_for()
            click('nav [title="实时监测"]')
            page.get_by_text("暂时读不到 Codex 的日志").wait_for()
            expect(app("codex").locator(".state")).to_have_text("暂时读不到日志")
            claude.prompt()
            shows(claude, "正在调用 00:")
            shows(codex, "刚刚结束|分钟前结束")
            says(r"^LiveClaude\S+00:\d\d$")
            move(home / "away", sessions)
            page.get_by_text("暂时读不到 Codex 的日志").wait_for(state="detached")

            # What was read before stays, until it is cleared. Then nothing speaks of the missing one.
            def clear():
                click('nav [title="数据源"]')
                wait(".source .danger")
                click(".source .danger")
                click("dialog .danger")
                wait('[data-total="0"]')
            move(projects, claude_home / "away")
            page.reload()
            page.get_by_text("暂时读不到 Claude Code 的日志").wait_for()
            overview(2105)
            alert.filter(has_text="读不到 Claude Code 的日志，当前显示上一次完整结果").wait_for()
            clear()
            page.reload()
            page.locator(".sub", has_text="Codex 会话").wait_for()
            # The background looks once a second, and until then the last view stays up.
            expect(page.locator(".live .app")).to_have_count(1)
            page.locator("main", has_text="Claude").wait_for(state="detached")
            overview(740)
            assert not page.locator(".sub .tabs").count() and not alert.count()
            assert page.locator(".ranking .tabs button").count() == 3
            clear()
            move(sessions, home / "away")
            move(claude_home / "away", projects)
            page.reload()
            page.locator(".sub", has_text="Claude Code 会话").wait_for()
            overview(1365)
            assert "Codex" not in page.locator("main").inner_text()
            move(home / "away", sessions)
            click('nav [title="数据源"]')
            click(".source .tools button:first-child")
            wait('[data-total="2105"]')
            clear()
            assert not errors, errors
            print("claude-ok")

        def check_tasks():
            """How far a session is, what happened while nobody was there, and how the other app takes over."""
            island = find("island.html")
            strip, card = island.locator("#strip"), island.locator("#card")
            rows, dialog = page.locator(".sessions tbody"), page.locator("dialog[open]")
            row = lambda name: rows.filter(has=page.locator("th b", has_text=name))
            section = lambda name: card.locator("section", has=island.locator("b", has_text=name))
            def says(text):
                strip.filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
            def shows(name, text, of=row):
                of(name).filter(has_text=re.compile(text, re.S)).wait_for(state="attached", timeout=10000)
            opened = lambda is_open, timeout=5000: island.locator("#island.open").wait_for(
                state="attached" if is_open else "detached", timeout=timeout)
            # What came out of a conversation, or out of a tool.
            words = ("看代码", "改登录页", "跑测试", "更新文档", "打包")
            seen = lambda: page.locator("body").inner_text() + card.text_content()
            def switch(name):
                click('button[title="设置"]')
                page.locator(".preferences").get_by_label(name).evaluate("el=>el.click()")
                page.keyboard.press("Escape")

            # How far it is comes from its own list. What the steps say stays out until asked for.
            nova = Claude("tasks-nova", "Nova", minutes_ago=2)
            nova.prompt("secret-5967")
            nova.ago = 0
            nova.plan(*words)
            nova.answer(200)
            shows("Nova", "第 1/5 步")
            nova.plan(advance=True)
            nova.plan(advance=True)
            shows("Nova", "正在调用 02:.*第 3/5 步")
            says(r"^NovaClaude3/5210\d\d:\d\d$")
            stages = lambda of: of.locator(".steps i").evaluate_all("els=>els.map(el=>el.dataset.stage)")
            for part in (row("Nova"), section("Nova")):
                assert stages(part) == ["done", "done", "doing", "pending", "pending"], stages(part)
            expect(strip.locator(".edge")).to_have_attribute("style", "width: 50%;")
            # It moves there.
            boxes = lambda: (strip.locator(".edge").bounding_box(), strip.bounding_box())
            half = lambda edge, line: abs(edge["width"] / line["width"] - .5) < .02
            soon(lambda: half(*boxes()))
            edge, line = boxes()
            assert half(edge, line), (edge, line)
            assert line["y"] + line["height"] - 3 <= edge["y"] <= line["y"] + line["height"] - 2, (edge, line)
            picture("tasks-strip", island)
            # Nobody has to wonder about a call that takes its time.
            nova.ago = .7
            nova.answer(0, tool="Bash", input={"command": "secret-5967"})
            nova.ago = 0
            shows("Nova", r"正在执行命令，已 4\d 秒 · 本轮 02:")
            shows("Nova", r"正在执行命令，已 4\d 秒第 3/5 步", section)
            nova.result()
            shows("Nova", "正在调用 0")
            for file in ("Nova\\src\\Login.tsx", "Nova\\src\\auth.ts", "Elsewhere\\notes.md"):
                nova.did("Edit", file_path="D:\\Projects\\" + file)
            row("Nova").locator("button").evaluate("el=>el.click()")
            dialog.get_by_text("项目里 2 个文件，不含命令改的").wait_for()
            assert "步骤写了什么属于对话内容" in dialog.inner_text() and stages(dialog)[2] == "doing"
            page.keyboard.press("Escape")
            assert not [word for word in (*words, "secret-5967") if word in seen()], seen()
            looks(fits(".sessions"), "tasks")
            switch("显示会话名称和步骤")
            shows("Nova", "第 3/5 步跑测试")
            shows("Nova", "第 3/5 步 · 跑测试", section)
            row("Nova").locator("button").evaluate("el=>el.click()")
            listed = lambda: dialog.locator(".plan li").evaluate_all("els=>els.map(el=>[el.dataset.stage,el.innerText.trim()])")
            soon(lambda: len(listed()) == 5)
            assert [text.split() for _, text in listed()] == [
                ["看代码"], ["改登录页"], ["跑测试", "正在做"], ["更新文档"], ["打包"]], listed()
            picture("tasks-details")
            page.keyboard.press("Escape")
            hover(island, True)
            picture("tasks-card", island)
            hover(island, False)
            switch("显示会话名称和步骤")
            shows("Nova", "第 3/5 步$|第 3/5 步claude")
            assert not [word for word in words if word in seen()], seen()

            # Nobody is there for 25 minutes. One is done with its list by then, one has failed, one has no list.
            absent = data / "idle"
            absent.write_text("1500")
            page.wait_for_timeout(2200)
            nova.plan(done=[3, 4, 5])
            nova.answer(300, stop="end_turn", text="secret-5967")
            work = profile / "work"
            (work / "Comet").mkdir(parents=True)
            comet = Claude("tasks-comet", "Comet", "claude-sonnet-5-6", minutes_ago=20, base=str(work))
            comet.prompt("先看看登录页")
            comet.prompt("<system-reminder>secret-5967</system-reminder>登录页加上错误提示，\n要能重试")
            comet.plan(*words[:4])
            comet.plan(advance=True)
            comet.did("Edit", file_path=f"{work}\\Comet\\src\\Login.tsx")
            comet.did("Edit", file_path=f"{work}\\secret-5967.ts")
            comet.answer(100, text="登录页改了一半。")
            comet.ago = 12
            resets = int(time.time()) + 3600
            comet.fail("usage_limit", resets)
            atlas = Codex("tasks-atlas", "gpt-live", "high", minutes_ago=15, project="Atlas")
            atlas.start()
            atlas.wants("导出改成 CSV")
            atlas.call(100)
            atlas.changes("D:\\Projects\\Atlas\\export.ts")
            atlas.says("导出改好了。")
            atlas.ago = 10
            atlas.call(400)
            atlas.end()
            shows("Comet", "失败 · 额度已用完")
            shows("Atlas", "分钟前结束")
            page.wait_for_timeout(1200)
            past = page.locator(".card.past")
            assert not past.count() and not card.locator(".way").count(), "nobody is back yet"
            absent.unlink()
            opened(True)
            summary = card.locator(".past")
            title = summary.locator(".title").inner_text().split()
            # Claude: 210 and 310 of the one, 110 of the other. Codex: 500.
            assert title == ["你离开了", "25", "分钟", "用了", "1.13k"], title
            told_rows = [" ".join(text.split()) for text in summary.locator("section").all_inner_texts()]
            assert len(told_rows) == 3, told_rows
            assert told_rows[0].startswith("Comet Claude 失败 · 额度已用完 停在第 2/4 步，改了 1 个文件 交给 Codex"), told_rows
            by_name = {text.split()[0]: text for text in told_rows}
            assert re.match(r"Nova Claude 做完了 改了 2 个文件，用时 02:\d\d ", by_name["Nova"]), told_rows
            assert re.match(r"Atlas Codex 本轮结束 改了 1 个文件，用时 05:0\d 500$", by_name["Atlas"]), told_rows
            picture("tasks-away", island)
            shown = past.inner_text()
            for part in ("你离开了 25 分钟", "做完了", "停在第 2/4 步，改了 1 个文件", "本轮结束"):
                assert part in shown, (part, shown)
            assert "secret-5967" not in seen()
            looks(fits(".past"), "tasks-away")
            # It goes by itself, and does not come again. For a while the card leads there.
            opened(False, 16000)
            island.reload()
            # Nobody has pointed at it, so the line still has what needs the user.
            says("^CometClaude失败 · 额度已用完$")
            hover(island, True)
            way = card.locator(".way", has_text="你离开了 25 分钟，用了")
            low = way.bounding_box()["y"]
            way.click()
            summary.wait_for()
            # It is smaller than the list. The card waits for a pointer that this leaves outside, but not for long.
            island.wait_for_timeout(1500)
            assert island.locator("#island").bounding_box()["height"] < low
            assert not island.locator("#island.near").count(), "it did not notice that the pointer is outside now"
            opened(True)
            opened(False, 6000)
            hover(island, True)
            way.click()
            card.get_by_label("返回会话列表").click()
            section("Comet").wait_for()
            past.get_by_label("收起摘要").evaluate("el=>el.click()")
            past.wait_for(state="detached")
            page.reload()
            # This connects the folders again. For up to a second no session is known, neither here nor in the island.
            wait(".sub")
            page.wait_for_timeout(2200)
            row("Comet").wait_for(state="attached")
            assert not past.count()

            # Nobody but the user opens the other app. Until then none of this can be used.
            shut = lambda place, app: place.get_by_text(f"{app} 还没打开，先手动打开它。", exact=True)
            costs = lambda place, app: place.get_by_text(f"填过去后，{app} 新会话里没发送的草稿会被替换。", exact=True)
            fills = lambda place, app: place.get_by_role("button", name=f"填到 {app}", exact=True)
            copies = lambda place: place.get_by_role("button", name="复制")
            def leads_there_once_open(place, app, name, of):
                (data / "closed").touch()
                way = place.get_by_role("button", name=f"先打开 {app}", exact=True)
                expect(way).to_be_disabled()
                expect(way).to_have_attribute("title", f"{app} 还没打开，先手动打开它。")
                assert not place.get_by_text(f"交给 {app}").count()
                picture(name, of)
                (data / "closed").unlink()
                expect(place.get_by_role("button", name=f"交给 {app}", exact=True)).to_be_enabled()
                assert not way.count()
            def stops_once_closed(where, place, app, name):
                (data / "closed").touch()
                shut(place, app).wait_for()
                expect(fills(place, app)).to_be_disabled()
                expect(copies(place)).to_be_disabled()
                assert not costs(place, app).count()
                picture(name, where)
                before = len(jumps())
                ask = "to => __TAURI_INTERNALS__.invoke('handover_open', { to, folder: null, text: 'x' }).catch(String)"
                assert where.evaluate(ask, app.lower()) == shut(place, app).inner_text()
                assert len(jumps()) == before, "it was opened"
                (data / "closed").unlink()
                costs(place, app).wait_for()
                expect(fills(place, app)).to_be_enabled()
                expect(copies(place)).to_be_enabled()
                assert not shut(place, app).count()

            # The other app takes over. All that it gets is what the user said and what was done in the project.
            leads_there_once_open(section("Comet"), "Codex", "tasks-first", island)
            way.click()
            leads_there_once_open(summary, "Codex", "tasks-away-first", island)
            card.get_by_label("返回会话列表").click()
            section("Comet").get_by_text("交给 Codex").click()
            panel = card.locator(".over")
            panel.locator("dd").first.wait_for()
            said = [part.split("\n") for part in panel.locator("dl > div").all_inner_texts()]
            assert said == [["目标", "先看看登录页"], ["补充", "登录页加上错误提示，要能重试"], ["已做", "看代码"],
                            ["还剩", "改登录页、跑测试、更新文档"], ["改过", "Login.tsx"]], said
            assert panel.locator(".title").inner_text().split() == ["把", "Comet", "交给", "Codex", "来自", "Claude"]
            stops_once_closed(island, panel, "Codex", "tasks-shut")
            # What it costs is said before, and what came of it takes that place.
            expect(fills(panel, "Codex")).to_have_accessible_description(costs(panel, "Codex").inner_text())
            picture("tasks-handover", island)
            fills(panel, "Codex").click()
            panel.get_by_text("已转到 Codex").wait_for()
            assert not costs(panel, "Codex").count()
            soon(lambda: len(jumps()) > len(went))
            link = jumps()[-1]["open"]
            goes(open=link)
            assert link.startswith("codex://threads/new?path="), link
            sent = {name: value for name, (value,) in parse_qs(urlsplit(link).query, strict_parsing=True).items()}
            assert sent["path"] == str(work / "Comet"), sent["path"]
            for part in ("接着做 Claude Code 没做完的任务。", "\n\n先看看登录页\n\n我又补充：登录页加上错误提示，\n要能重试\n",
                         "- [x] 第 1 步 看代码", "- [ ] 第 2 步 改登录页（做到这一步）", "- [ ] 第 4 步 更新文档",
                         "Claude 停下前最后说：登录页改了一半。", "- `src\\Login.tsx`", f"停下的原因：额度已用完，{when(resets)} 重置",
                         f"项目目录：`{work}\\Comet`", "分支：`login`"):
                assert part in sent["prompt"], (part, sent["prompt"])
            assert "secret-5967" not in link and "API Error" not in link, sent["prompt"]
            panel.get_by_text("复制", exact=True).click()
            panel.get_by_text("已复制").wait_for()
            goes(copy=sent["prompt"])
            card.get_by_label("返回会话列表").click()
            section("Comet").wait_for()
            hover(island, False)

            # In the main window the whole text can be read before, here for the other way round and by keyboard.
            button = lambda name: dialog.get_by_role("button", name=name)
            def enter(target):
                target.focus()
                page.keyboard.press("Enter")
            enter(row("Atlas").locator("button"))
            leads_there_once_open(dialog, "Claude", "tasks-details-first", page)
            enter(button("交给 Claude"))
            text = dialog.get_by_label("要交过去的内容")
            text.wait_for()
            assert page.evaluate("document.activeElement.innerText") == "返回"
            assert dialog.locator("h2").inner_text() == "把 Atlas 交给 Claude"
            assert not dialog.locator(".banner").count()
            whole = text.input_value()
            assert whole.startswith("在 Codex 做过的基础上继续。") and whole.endswith("接下来要做的是："), whole
            for part in ("\n\n导出改成 CSV\n", "Codex 的回答：\n\n导出改好了。\n", "- `export.ts`"):
                assert part in whole, (part, whole)
            stops_once_closed(page, dialog, "Claude", "tasks-text-shut")
            expect(fills(dialog, "Claude")).to_have_accessible_description(costs(dialog, "Claude").inner_text())
            looks(fits("dialog[open]"), "tasks-text")
            enter(button("填到 Claude"))
            dialog.get_by_text("已转到 Claude").wait_for()
            assert not costs(dialog, "Claude").count()
            soon(lambda: len(jumps()) > len(went))
            link = jumps()[-1]["open"]
            goes(open=link)
            # That folder does not exist here, so the user picks one there.
            assert link.startswith("claude://code/new?q="), link
            assert parse_qs(urlsplit(link).query, strict_parsing=True) == {"q": [whole]}
            enter(button("复制全文"))
            goes(copy=whole)
            enter(button("返回"))
            expect(button("交给 Claude")).to_be_focused()
            page.keyboard.press("Escape")
            comet.ago = 0
            comet.prompt()
            shows("Comet", "正在调用 00:")
            assert not section("Comet").get_by_text("交给").count(), "it goes on by itself"
            row("Comet").locator("button").evaluate("el=>el.click()")
            button("交给 Codex").evaluate("el=>el.click()")
            dialog.locator(".banner", has_text="它还在进行").wait_for()
            page.keyboard.press("Escape")

            # Whoever does not want to be disturbed can still look it up, and it can be turned off.
            card.get_by_label("免打扰").evaluate("el=>el.click()")
            expect(card.get_by_label("免打扰")).to_have_attribute("aria-pressed", "true")
            absent.write_text("900")
            page.wait_for_timeout(2200)
            absent.unlink()
            # Away again after a glance, which counts as one absence. It was put away before, so it is a new one.
            past.get_by_text(re.compile("你离开了 2[5-9] 分钟")).wait_for()
            card.locator(".way").wait_for(state="attached")
            page.wait_for_timeout(1200)
            opened(False)
            click('button[title="设置"]')
            page.locator(".preferences").get_by_label("回来时汇总").select_option("0")
            page.keyboard.press("Escape")
            card.locator(".way").wait_for(state="detached")
            past.wait_for(state="detached")
            assert jumps() == went, (jumps(), went)
            assert not errors, errors
            print("tasks-ok")

        def check_older():
            """A session that ran out of quota yesterday is found today, and the other app takes over from there."""
            panel, dialog = page.locator(".sessionPanel"), page.locator("dialog[open]")
            fold = panel.get_by_role("button", name="更早的会话")
            listed = panel.locator(".older")
            row = lambda name: listed.locator("[data-state]").filter(has=page.locator("b", has_text=name))
            said = lambda of: " ".join(of.inner_text().split())
            session, comet_ended, atlas_ended, nova_ended = left_behind
            def day(t):
                """The heading of a day."""
                at = date.fromtimestamp(t)
                past = (date.today() - at).days
                name = f"{at.month} 月 {at.day} 日 周{'一二三四五六日'[at.weekday()]}"
                return ("今天", "昨天")[past] if past < 2 else name
            clock = lambda t: f"{datetime.fromtimestamp(t):%H:%M}"
            # Nothing runs, and that is where somebody looks for the one of yesterday. It is only read when asked for.
            panel.get_by_text("近 30 分钟没有调用").wait_for()
            expect(fold).to_have_attribute("aria-expanded", "false")
            assert "没做完的可以交给另一个应用" in said(fold)
            assert not listed.count() and "Comet" not in page.locator("body").inner_text()
            picture("older-closed")
            fold.focus()
            page.keyboard.press("Enter")
            row("Comet").wait_for()
            expect(fold).to_have_attribute("aria-expanded", "true")
            days = lambda: listed.locator("h3").all_inner_texts()
            # The last two days that have any. The first log has calls from just after midnight.
            assert days() == ["今天", day(comet_ended)], days()
            names = lambda: listed.locator("[data-state] b").all_inner_texts()
            assert names()[1:] == ["Comet", "Atlas"], names()
            comet = said(row("Comet"))
            began = comet_ended - 90 * 60
            began = clock(began) if day(began) == day(comet_ended) else when(began)
            assert re.fullmatch(
                rf"Comet {began} 开始 · 停在第 2/3 步 · .*work {clock(comet_ended)} 额度已用完 交给 Codex", comet), comet
            assert re.search(rf"^Atlas .*{clock(atlas_ended)} 本轮结束 交给 Claude$", said(row("Atlas"))), said(row("Atlas"))
            assert "Synthetic title" not in said(listed) and "secret-5967" not in page.content()
            looks(fits(".sessionPanel"), "older")
            # What is a week old is left out. The logs of Codex are compressed by then.
            more = listed.get_by_role("button", name="显示更多 · 还有 1 个")
            more.press("Enter")
            row("Nova").wait_for()
            assert days()[2:] == [day(nova_ended)] and not more.count(), days()
            assert "可能已中断" in said(row("Nova")) and "Gone" not in said(listed)
            columns = lambda: listed.locator("time").evaluate_all("els=>els.map(el=>Math.round(el.getBoundingClientRect().x))")
            lined_up = columns()
            assert len(lined_up) == 4 and len(set(lined_up)) == 1, lined_up
            picture("older-all")

            # Several of one project look alike until they have their names. The setting for that is one click away.
            hint = listed.get_by_text("显示会话名称和步骤")
            hint.wait_for()
            listed.get_by_role("button", name="打开设置").press("Enter")
            names_on = page.locator(".preferences").get_by_label("显示会话名称和步骤")
            names_on.evaluate("el=>el.click()")
            page.keyboard.press("Escape")
            row("Comet").filter(has_text="Synthetic title").wait_for()
            hint.wait_for(state="detached")
            picture("older-names")

            # Nobody but the user opens the other app.
            (data / "closed").touch()
            shut = row("Comet").get_by_role("button", name="先打开 Codex", exact=True)
            expect(shut).to_be_disabled()
            expect(shut).to_have_attribute("title", "Codex 还没打开，先手动打开它。")
            assert columns() == lined_up, (columns(), lined_up)
            picture("older-first")
            (data / "closed").unlink()

            # One click from the list to the text that goes over.
            way = row("Comet").get_by_role("button", name="交给 Codex", exact=True)
            expect(way).to_be_enabled()
            way.focus()
            page.keyboard.press("Enter")
            text = dialog.get_by_label("要交过去的内容")
            text.wait_for()
            assert dialog.locator("h2").inner_text() == "把 Comet 交给 Codex"
            whole = text.input_value()
            for part in ("接着做 Claude Code 没做完的任务。", "\n\n登录页加上错误提示\n", "- [x] 第 1 步 看代码",
                         "Claude 停下前最后说：登录页改了一半。", "- `src\\Login.tsx`", "停下的原因：额度已用完，"):
                assert part in whole, (part, whole)
            assert not dialog.locator(".banner").count(), dialog.inner_text()
            picture("older-text")
            dialog.get_by_role("button", name="填到 Codex").press("Enter")
            dialog.get_by_text("已转到 Codex").wait_for()
            soon(lambda: len(jumps()) > len(went))
            link = jumps()[-1]["open"]
            goes(open=link)
            sent = {name: value for name, (value,) in parse_qs(urlsplit(link).query, strict_parsing=True).items()}
            assert link.startswith("codex://threads/new?") and sent == {
                "path": str(profile / "work/Comet"), "prompt": whole}, sent
            # Back from there are its details. They say when it was, and lead to the session itself.
            dialog.get_by_role("button", name="返回").press("Enter")
            assert f"{when(comet_ended)} 失败 · 额度已用完" in dialog.locator(".state").inner_text()
            page.keyboard.press("Escape")
            row("Atlas").locator("button").first.press("Enter")
            assert f"{when(atlas_ended)} 结束" == dialog.locator(".state").inner_text()
            dialog.get_by_role("button", name="回到会话").press("Enter")
            goes(open="codex://threads/older-atlas")
            page.keyboard.press("Escape")
            # Whatever was silent for days does not go on by itself.
            row("Nova").get_by_role("button", name="交给 Codex").press("Enter")
            text.wait_for()
            assert "可能已中断，3 天没有新记录" in text.input_value(), text.input_value()
            assert not dialog.locator(".banner").count(), dialog.inner_text()
            page.keyboard.press("Escape")

            # It stays open while the user looks at something else.
            click('nav [title="用量概览"]')
            click('nav [title="实时监测"]')
            row("Comet").wait_for()
            # Whoever goes on with one finds it in the list above, and only there.
            session.ago = 0
            session.prompt()
            page.locator(".sessions tbody", has_text="Comet").wait_for()
            row("Comet").wait_for(state="detached")
            row("Atlas").wait_for()
            assert not hint.count(), "the others have no names to show"
            picture("older-resumed")
            fold.press("Enter")
            listed.wait_for(state="detached")
            assert not errors, errors
            print("older-ok")

        def check_reminders():
            """What the island does by itself: it grows for a moment, and leaves a mark until somebody has looked."""
            island = find("island.html")
            shell, strip, notice = (island.locator(sel) for sel in ("#island", "#strip", "#notice"))
            def says(text, of=strip):
                of.filter(has_text=re.compile(text)).wait_for(state="attached", timeout=10000)
            def grows(on=True, timeout=10000):
                island.locator("#island.notice").wait_for(state="attached" if on else "detached", timeout=timeout)
            def size():
                box = shell.bounding_box()
                return round(box["width"]), round(box["height"])
            def settles(fits):
                soon(lambda: fits(*size()))
                assert fits(*size()), size()
            def marked(*expected):
                """The other sessions at the end of the line. Those at work have the first letter of their project."""
                marks = lambda: strip.locator(".other").evaluate_all("els=>els.map(el=>[el.dataset.state, el.textContent])")
                soon(lambda: marks() == [[*mark] for mark in expected])
                assert marks() == [[*mark] for mark in expected], (marks(), strip.text_content())
            def tell(command, **edit):
                island.evaluate("([command, edit])=>__TAURI_INTERNALS__.invoke(command, {edit})", [command, edit])
            def lasts(seconds):
                tell("island_settings", noticeSeconds=seconds)
                # The page asks for it once a second.
                island.wait_for_timeout(1500)
            def press(part):
                box = part.bounding_box()
                island.mouse.click(box["x"] + box["width"] / 2, box["y"] + box["height"] / 2)
            looks = lambda: island.evaluate("track.looks.splice(0)")
            away = lambda: island.mouse.move(400, 590)
            cuts = []
            island.on("request", lambda r: cuts.append(r.post_data_json["rect"]) if r.url.endswith("/island_shape") else None)
            # What decides whether it hides for those who do not want to see it without a reason.
            idles = []
            island.on("request", lambda r: idles.append(r.post_data_json["idle"]) if r.url.endswith("/island_place") else None)
            def has_nothing_to_say(yes=True):
                soon(lambda: idles[-1:] == [yes])
                assert idles[-1:] == [yes], (idles[-3:], strip.text_content())
            island.evaluate("""()=>{
                const el = document.querySelector("#island"), now = () => performance.now();
                window.track = {looks: [], stays: [], frames: [], cuts: [], motions: []};
                new MutationObserver(() => track.looks.push(el.className)).observe(el, {attributeFilter: ["class"]});
                new PerformanceObserver((list) => track.cuts.push(...list.getEntries().filter((e) => e.name.endsWith("/island_shape"))
                    .map((e) => [e.startTime, e.responseEnd]))).observe({type: "resource"});
                let entered = 0;
                el.addEventListener("pointerenter", () => { entered = now(); });
                el.addEventListener("pointerleave", () => track.stays.push(now() - entered));
                document.addEventListener("animationstart", (e) => track.motions.push(e.animationName));
                const rim = document.querySelector("#rim");
                (function look() {
                    // What can be seen is cut out of the whole window: so far in from the top, the right, the bottom and the left.
                    const [top, right = top, bottom = top, left = right] = getComputedStyle(rim).clipPath
                        .match(/^inset\\((.*) round/)[1].split(" ").map(parseFloat);
                    track.frames.push([now(), left, top, 800 - right, 600 - bottom]);
                    requestAnimationFrame(look);
                })();
            }""")
            def within():
                """Windows draws nothing outside of the part that was asked for, so no moment may reach beyond it."""
                island.wait_for_timeout(1000)
                seen = island.evaluate("track")
                spans = sorted(seen["cuts"])
                assert len(spans) == len(cuts) > 3, (len(spans), len(cuts))
                frames, checked = seen["frames"], 0
                for at, left, top, right, bottom in frames:
                    sure = [i for i, (_, end) in enumerate(spans) if end <= at]
                    if not sure:
                        continue
                    for (begin, _), (x, y, width, height) in zip(spans[sure[-1]:], cuts[sure[-1]:]):
                        if begin <= at:
                            checked += 1
                            assert x - .6 <= left and y - .6 <= top and right <= x + width + .6 and bottom <= y + height + .6, (
                                at, (left, top, right, bottom), (x, y, width, height))
                assert checked > 100, (checked, len(frames))
                # And in the end it is no larger than what can be seen, so that clicks beside it reach what is behind.
                _, left, top, right, bottom = frames[-1]
                ends = [left, top, right - left, bottom - top]
                assert all(abs(a - b) < .01 for a, b in zip(ends, cuts[-1])), (ends, cuts[-1])

            held = browser.contexts[0].new_cdp_session(island)
            def trembles(on, words, moments):
                """How far words move to and fro while the edges around them do, in pixels of the screen. Each moment
                is held and photographed, so the speed of this PC plays no part."""
                held.send("Animation.enable")
                held.send("Animation.setPlaybackRate", {"playbackRate": 0})
                hover(island, on)
                shots = []
                for t in moments:
                    island.evaluate("t=>document.getAnimations().forEach((a)=>{a.pause(); a.currentTime = t})", t)
                    clip = {"x": 0, "y": 0, "width": 800, "height": 60, "scale": 1}
                    shots.append(held.send("Page.captureScreenshot", {"format": "png", "clip": clip})["data"])
                island.evaluate("document.getAnimations().forEach((a)=>a.finish())")
                held.send("Animation.setPlaybackRate", {"playbackRate": 1})
                # Where the middle of what is bright is, to a fraction of a pixel. All around it is black.
                middles = words.evaluate("""async (el, shots)=>{
                    const range = document.createRange();
                    range.selectNodeContents(el);
                    const box = range.getBoundingClientRect();
                    return Promise.all(shots.map(async (shot)=>{
                        const image = new Image();
                        image.src = "data:image/png;base64," + shot;
                        await image.decode();
                        const k = image.width / 800, to = new OffscreenCanvas(image.width, image.height).getContext("2d");
                        to.drawImage(image, 0, 0);
                        const [width, height] = [Math.ceil(box.width * k) + 6, Math.ceil(box.height * k)];
                        const {data} = to.getImageData(Math.floor(box.x * k) - 3, Math.floor(box.y * k), width, height);
                        let [all, x, y] = [0, 0, 0];
                        for (let i = 0; i < width * height; i++) {
                            all += data[4 * i];
                            x += data[4 * i] * (i % width);
                            y += data[4 * i] * Math.floor(i / width);
                        }
                        return [x / all, y / all, all];
                    }));
                }""", shots)
                light = [all for _, _, all in middles]
                assert min(light) > .8 * max(light) > 0, ("these words were not there all the time", light)
                return [round(max(at) - min(at), 2) for at in list(zip(*middles))[:2]]

            # Nothing to do: it takes up less room than the line of a session.
            says("^今日1.90k$")
            settles(lambda width, height: height == 24)
            has_nothing_to_say()
            idle = size()
            atlas = Codex("island-atlas", "gpt-live", "high", minutes_ago=3, project="Atlas")
            atlas.start()
            atlas.ago = 0
            atlas.call(300)
            nova = Claude("island-nova", "Nova", minutes_ago=2)
            nova.prompt()
            nova.ago = 0
            nova.plan("one", "two", "three", "four", "five")
            nova.plan(advance=True)
            nova.answer(200)
            # The one that has been at work the longest has the line. The other one is a ring with its letter.
            says(r"^AtlasCodex300\d\d:\d\dN$")
            marked(("running", "N"))
            settles(lambda width, height: height == 30 and width > idle[0])
            if "--island" in sys.argv:
                ring = strip.locator(".other")
                expect(ring.locator("circle").last).to_have_attribute("stroke-dasharray", "30 100")
                picture("island-two", island)

                # New usage makes the dot beat once. Apart from that nothing moves, however long somebody works.
                island.evaluate("track.motions = []")
                beats = lambda: island.evaluate("track.motions.filter(name=>name==='beat').length")
                atlas.call(100)
                says(r"^AtlasCodex400")
                soon(beats)
                island.wait_for_timeout(2500)
                assert beats() == 1, island.evaluate("track.motions")
                assert not island.evaluate("document.getAnimations().length"), "something never comes to rest"

                # Whoever passes over it does not want the card. It only swells a little, at once.
                plain = size()
                for attempt in range(6):
                    looks()
                    island.evaluate("track.frames = []")
                    island.mouse.move(400, 10)
                    island.wait_for_timeout(250)
                    away()
                    stay = island.evaluate("track.stays.at(-1)")
                    if stay < 420:
                        break
                    island.wait_for_timeout(1000)
                assert stay < 420, stay
                island.wait_for_timeout(800)
                assert not any("open" in look for look in looks()), "the card opened after " + str(round(stay)) + " ms"
                wide, high = island.evaluate("[1, 2].map(n=>Math.max(...track.frames.map(f=>f[n+2]-f[n])))")
                assert plain[0] + 4 <= wide <= plain[0] + 16 and plain[1] + 2 <= high <= plain[1] + 8, (plain, wide, high)
                settles(lambda *now: now == plain)
                # Resting on it opens the card. Its edges move and nothing else does, on the way there and back.
                grown = trembles(True, island.locator(".summary"), range(200, 481, 20))
                shrunk = trembles(False, strip.locator(".name"), range(170, 391, 20))
                assert max(grown + shrunk) < .2, ("words tremble by so many pixels", grown, shrunk)
                # Neither do they go too far at first, nor back on their way.
                for on in (True, False):
                    island.evaluate("track.frames = []")
                    hover(island, on)
                    island.wait_for_timeout(700)
                    wide = [round((right - left) * (1 if on else -1), 1) for _, left, _, right, _ in island.evaluate("track.frames")]
                    assert wide == sorted(wide) and len(set(wide)) > 9, (on, wide)

                # The end of a longer turn: it grows by itself, says so, and goes back after a while.
                lasts(3)
                nova.plan(done=[2, 3, 4, 5])
                nova.answer(300, stop="end_turn")
                grows()
                began = time.time()
                said = " ".join(notice.inner_text().split())
                assert re.fullmatch(r"Nova 做完了 Claude · 520 · 用时 02:\d\d 去看看", said), said
                settles(lambda width, height: height == 62 and 280 <= width <= 400)
                picture("island-notice", island)
                grows(False)
                assert 2 < time.time() - began < 5, time.time() - began
                # The mark stays, and it leads there.
                says(r"^AtlasCodex400\d\d:\d\d$")
                marked(("finished", ""))
                picture("island-mark", island)
                island.wait_for_timeout(2000)
                marked(("finished", ""))
                press(strip.locator(".other"))
                goes(front="Claude")
                away()
                marked()

                # Somebody has to approve. While the pointer is on it, it stays, and the card waits.
                nova.prompt()
                nova.does("waiting", "permission prompt")
                grows()
                says(r"^Nova等你批准 00:0\dClaude · 另有 1 个在跑去处理$", notice)
                settles(lambda width, height: height == 62)
                picture("island-approval", island)
                looks()
                def move_on_it():
                    for x in (370, 400):
                        island.mouse.move(x, 15)
                move_on_it()
                island.wait_for_timeout(4000)
                assert all("notice" in look and "open" not in look for look in looks()), "it did not stay as it was"
                assert "notice" in shell.get_attribute("class")
                away()
                grows(False, 2000)
                says(r"^NovaClaude等你批准 00:\d\dA$")
                nova.does("busy")
                says("^AtlasCodex400")
                # When it is settled under the pointer, the card still waits until somebody moves on.
                nova.does("waiting", "permission prompt")
                grows()
                move_on_it()
                island.wait_for_timeout(700)
                nova.does("busy")
                grows(False)
                island.wait_for_timeout(1000)
                assert not any("open" in look for look in looks()), "the card came up instead"
                move_on_it()
                island.locator("#island.open").wait_for(state="attached", timeout=2000)
                hover(island, False)
                # A click on the button is all that somebody wants who has only just got there. The line is below it then.
                nova.does("waiting", "permission prompt")
                grows()
                island.wait_for_timeout(700)
                looks()
                box = notice.locator("button").bounding_box()
                island.mouse.click(box["x"] + 8, box["y"] + 3)
                goes(front="Claude")
                island.wait_for_timeout(1000)
                assert shell.evaluate("el=>el.matches(':hover')"), (box, size())
                assert not any("open" in look for look in looks()), "the card came up after the click"
                away()
                grows(False, 1500)
                says(r"^AtlasCodex400\d\d:\d\d$")
                marked()
                within()
            else:
                at_work = r"^NovaClaude2/5210\d\d:\d\d$"
                # A click that was meant for what was there before does not lead away.
                island.evaluate("""()=>{
                    const el = document.querySelector("#island");
                    new MutationObserver((_, me) => {
                        if (!el.classList.contains("notice")) return;
                        me.disconnect();
                        for (const part of ["#notice", "#notice button"])
                            for (const type of ["pointerdown", "click"])
                                document.querySelector(part).dispatchEvent(new PointerEvent(type, {bubbles: true}));
                        track.early = true;
                    }).observe(el, {attributeFilter: ["class"]});
                }""")
                lasts(15)
                nova.does("waiting", "permission prompt")
                grows()
                soon(lambda: island.evaluate("track.early"))
                assert island.evaluate("track.early")
                # What is over now does not take the place of what waits.
                atlas.end()
                marked(("finished", ""))
                assert "Nova" in notice.inner_text() and jumps() == went, (notice.inner_text(), jumps())
                # Once that is settled, there is nothing to tell any more.
                nova.does("busy")
                grows(False, 3000)
                says(at_work)
                marked(("finished", ""))
                hover(island, True)
                hover(island, False)
                marked()
                within()

                # It comes up under a pointer that somebody has left there. That does not hold it.
                lasts(3)
                island.mouse.move(400, 45)
                nova.does("waiting", "permission prompt")
                grows()
                grows(False, 5000)
                away()
                nova.does("busy")
                says(at_work)

                # Whoever does not want to be disturbed only gets the mark. So does whoever turned the rest off.
                def ends_quietly(name):
                    log = Codex("island-" + name, "gpt-live", "low", minutes_ago=3, project=name)
                    log.start()
                    says(f"^{name}Codex0" + r"\d\d:\d\dN$")
                    looks()
                    log.ago = 0
                    log.end()
                    says(at_work)
                    marked(("finished", ""))
                    island.wait_for_timeout(1500)
                    assert not any("notice" in look for look in looks()), name
                    hover(island, True)
                    hover(island, False)
                    marked()
                moon = island.locator("#card").get_by_label("免打扰")
                tell("notify_settings", quiet="hour")
                expect(moon).to_have_attribute("aria-pressed", "true")
                ends_quietly("Comet")
                tell("notify_settings", quiet="off")
                expect(moon).to_have_attribute("aria-pressed", "false")
                lasts(0)
                ends_quietly("Harbor")

                # With nothing else to show the line keeps the last one that ended, for as long as it takes.
                lasts(3)
                nova.quit()
                vega = Claude("island-vega", "Vega", minutes_ago=2)
                vega.prompt()
                vega.ago = 0
                vega.answer(100, stop="end_turn")
                grows()
                says(r"^Vega这一轮结束了Claude · 110 · 用时 02:0\d去看看$", notice)
                grows(False)
                island.wait_for_timeout(1500)
                says(r"^VegaClaude本轮110用时02:0\d$")
                has_nothing_to_say(False)
                press(strip)
                goes(front="Claude")
                away()
                says(r"^今日2.52k$")
                settles(lambda width, height: height == 24)
                has_nothing_to_say()

                # There is room for three of them.
                crowd = [Codex("island-" + name, "gpt-live", "low", 2 - n / 10, project=name)
                         for n, name in enumerate(("Orbit", "Pine", "Quill", "Rhea", "Sable"))]
                for log in crowd:
                    log.start()
                says(r"^OrbitCodex0\d\d:\d\dPQR\+1$")
                picture("island-crowd", island)
                # Without motion everything is there at once.
                island.emulate_media(reduced_motion="reduce")
                crowd[1].ago = 0
                crowd[1].end("usage_limit_exceeded")
                grows()
                assert not island.evaluate("document.getAnimations().length"), "it moves"
                assert size()[1] == 62, size()
                says(r"^Pine失败 · 额度已用完Codex · 另有 4 个在跑去看看$", notice)
                grows(False)
                says(r"^PineCodex失败 · 额度已用完OQR\+1$")
                within()
                # There is nothing left to tell about once the folders are gone.
                click('nav [title="数据源"]')
                click(".source .danger")
                click("dialog .danger")
                says("^等待日志$")
            assert not errors, errors
            print("island-ok" if "--island" in sys.argv else "notices-ok")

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
        def check_opening(grow):
            """The robot covers the loading, then becomes the logo of the side bar."""
            page.add_init_script("""(() => {
              const seen = window.__opening = [];
              const see = (s) => { const el = document.querySelector(s); return el && +getComputedStyle(el).opacity; };
              const look = () => {
                const robot = document.querySelector('.robot'), logo = document.querySelector('.brand img');
                if (logo) {
                  const [a, b] = [robot ?? logo, logo].map((el) => el.getBoundingClientRect());
                  seen.push({ at: performance.now(), robot: robot ? see('.robot') : null, x: robot?.getBoundingClientRect().x, page: see('.layout'), logo: see('.brand img'),
                    cards: document.querySelectorAll('.live .app').length,
                    off: Math.max(Math.abs(a.x - b.x), Math.abs(a.y - b.y), Math.abs(a.width - b.width)) });
                }
                requestAnimationFrame(look);
              };
              look();
            })()""")
            def play(cards=True, theme=None):
                page.reload()
                page.locator(".robot").wait_for(state="attached")
                if theme:
                    assert page.get_attribute("html", "data-fd-theme") == theme
                page.locator(".robot").wait_for(state="detached", timeout=8000)
                wait(".layout")
                page.wait_for_timeout(100)
                seen = page.evaluate("window.__opening")
                robot = [s for s in seen if s["robot"] is not None]
                last, after = robot[-1], [s for s in seen if s["at"] > robot[-1]["at"]]
                # Nothing of the page shows before it is complete, and nothing blinks once it does.
                first = next(s for s in robot if s["page"])
                assert first["cards"] or not cards, first
                assert len({s["x"] for s in robot if s["at"] < first["at"] - 100}) == 1, "it was pushed aside"
                assert all(s["logo"] == 0 or s["robot"] < 1 for s in robot), "two robots at once"
                assert after and all(s["page"] == 1 and s["logo"] == 1 for s in after), after[:3]
                assert not page.evaluate("document.getAnimations().filter((a) => a.effect.target.closest('.layout') && a.playState !== 'finished'"
                                         " && !(a instanceof CSSAnimation || a instanceof CSSTransition)).length")
                return first["at"] - robot[0]["at"], last
            # Tests start without it. This file asks for it.
            assert not page.evaluate("document.querySelector('.robot')")
            (data / "opening").touch()
            for theme in ("dark", "light"):
                page.evaluate(f"localStorage.theme = '{theme}'")
                for width in (1280, 770):
                    page.set_viewport_size({"width": width, "height": 700})
                    waited, last = play(theme=theme)
                    assert waited < 2000, waited
                    assert last["off"] < 2, ("it missed the logo", width, last)
            # A long scan does not hold it back for longer than this.
            grow(6)
            waited, _ = play()
            assert 2400 < waited < 3200 and page.locator('[aria-label="刷新"][aria-busy="true"], .live .app').count(), waited
            settle = page.locator('[aria-label="刷新"][aria-busy="false"]')
            click('nav [title="用量概览"]')
            settle.wait_for(state="attached", timeout=30000)
            # Without motion it only fades.
            page.emulate_media(reduced_motion="reduce")
            _, last = play()
            assert last["off"] > 100, last
            page.emulate_media(reduced_motion=None)
            (data / "opening").unlink()
        def check_start():
            """The last result comes first, and whoever looks at it keeps their place."""
            total = 700
            scanning = page.locator(".banner", has_text="正在扫描 Codex 的日志")
            busy = page.locator('[aria-label="刷新"][aria-busy="true"]')
            idle = page.locator('[aria-label="刷新"][aria-busy="false"]')
            def settles():
                page.locator(f'[data-total="{total}"]').first.wait_for(state="attached", timeout=30000)
                idle.wait_for(state="attached", timeout=30000)
            def grow(seconds):
                """One more session."""
                nonlocal total
                write_long(f"more-{total}", seconds)
                total += 700
                return total - 700

            click('nav [title="用量概览"]')
            settles()
            click('nav [title="数据源"]')
            click(".source .danger")
            click("dialog .danger")
            click('nav [title="用量概览"]')
            wait('[data-total="0"]')
            # Nothing is known, so there is only the progress.
            page.reload()
            scanning.wait_for(state="attached")
            click('nav [title="用量概览"]')
            assert not page.locator("[data-total]:not([data-total='0'])").count()
            settles()
            before = page.locator(".notice small").inner_text()

            old = grow(4)
            page.reload()
            click('nav [title="用量概览"]')
            wait(f'[data-total="{old}"]')
            assert busy.count() and not page.locator(".banner").count(), "it was not quiet"
            assert page.locator(".notice small").inner_text() == before
            # What is chosen by now is still chosen later.
            click(".fd-segmented label:last-child input")
            page.locator(".hit button").nth(29).wait_for(state="attached")
            click(".ranking .item")
            wait(".chips button")
            chosen = page.locator(".chips").inner_text()
            scanning.wait_for(state="attached")
            assert page.locator(f'[data-total="{old}"]').count() and busy.count()
            picture("start")
            settles()
            assert page.locator(".hit button").count() == 30
            assert page.locator(".chips").inner_text() == chosen
            assert not page.locator(".banner").count()

            # A scan that is stopped leaves the last result.
            old = grow(3)
            page.reload()
            page.locator(".banner button", has_text="取消扫描").wait_for(state="attached")
            click(".banner button")
            wait('[role="alert"]')
            assert "没有更新成功，显示的是上次的结果。" in page.locator('[role="alert"]').inner_text()
            overview(old)
            click('[aria-label="刷新"]')
            settles()
            assert not page.locator('[role="alert"]').count()

            # A start with nothing left from before never says that there are no logs.
            page.evaluate("localStorage.codexAutoStart = 'off'")
            page.reload()
            wait(".live .empty")
            page.wait_for_timeout(1500)
            page.evaluate("localStorage.codexAutoStart = 'on'")
            page.add_init_script("setInterval(()=>{if(document.querySelector('.live .empty'))window.__empty=true},10)")
            page.reload()
            wait(".live .app")
            assert not page.evaluate("window.__empty"), "it said that there are no logs"
            check_opening(grow)
            assert not errors, errors
            print("start-ok")
        if start:
            check_start()
            page.evaluate("document.title='agentdesk-smoke-ok'")
            process.wait(8)
            sys.exit()
        if several:
            wait(".sub")
            check_sessions()
            sys.exit()
        if quota or both or progress or older or reminders:
            wait(".sub")
            (check_claude if both else check_tasks if progress else check_older if older
             else check_reminders if reminders else check_quota)()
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
            assert "未加载本机会话" in page.locator('[role="alert"]').inner_text()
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
        expect(page.locator("nav img")).to_have_count(4)
        page.wait_for_function("[...document.querySelectorAll('aside img')].every(i=>i.naturalWidth>0)")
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
            wait(".live .app")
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
                    assert page.locator(".spark").count()==1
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
        assert "完整副本" in page.locator(".file").first.inner_text()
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
    for session in Claude.opened:
        session.quit()
    if process.poll() is None:
        process.terminate()
        process.wait(8)
    elif sys.exc_info()[0] not in (None, SystemExit):
        print("the app had already ended, with code", process.returncode)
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
