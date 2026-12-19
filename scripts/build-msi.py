"""Build a per-user x64 MSI and a standalone Windows setup EXE."""
import ctypes as c
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import uuid
import zipfile


ROOT = Path(__file__).resolve().parents[1]
CONFIG = json.loads((ROOT / "src-tauri/desktop/tauri.conf.json").read_text())
VERSION = CONFIG["version"]
NAME = f"AgentDesk-{VERSION}-x64"
PAYLOAD = {
    "Program": ("agentdesk.exe", ROOT / "target/release/agentdesk.exe"),
    "Guide": ("README.txt", ROOT / "docs/trial/README.txt"),
    "Notices": ("NOTICES.txt", ROOT / "target/trial/NOTICES.txt"),
}
msi = c.WinDLL("msi.dll")
handle = c.c_uint


def notices():
    packages = json.loads(subprocess.check_output([
        "cargo", "metadata", "--format-version=1", "--locked", "--offline",
        "--filter-platform", "x86_64-pc-windows-msvc", "--features", "agentdesk-probe/desktop"
    ], cwd=ROOT))["packages"]
    tree = subprocess.check_output([
        "cargo", "tree", "--frozen", "-p", "agentdesk-probe", "--features", "desktop",
        "--prefix", "none", "--edges", "normal", "--format", "{p}"
    ], cwd=ROOT).decode().splitlines()
    deps = {line.removesuffix(" (*)") for line in tree}
    sections = {}

    def include(component, path):
        content = path.read_text(encoding="utf-8-sig", errors="replace").strip()
        sections.setdefault(content, []).append(component)

    for filename in ("NOTICE", "LICENSE"):
        include("Apache ECharts 6.0.0", ROOT / "public/echarts" / filename)
    for name in ("react", "react-dom", "@tauri-apps/api"):
        base = ROOT / "node_modules" / name
        for path in sorted(base.glob("LICENSE*")):
            include(name, path)
    entries = []
    for item in packages:
        name = item["name"] + " v" + item["version"]
        if name not in deps:
            continue
        entries.append(name + "  " + str(item["license"]))
        for path in sorted(Path(item["manifest_path"]).parent.iterdir()):
            if path.is_file() and path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")):
                include(name, path)
    return "\n".join(entries) + "\n\n" + "\n\n".join(
        ", ".join(names) + "\n" + body for body, names in sections.items()
    )


def call(api, *args):
    status = getattr(msi, api)(*args)
    if status:
        raise OSError(status, f"{api}: {c.FormatError(status)}")


def build(tmp, package):
    # File identifiers must match cabinet entry names.
    ddf = tmp / "files.ddf"
    for key, (_, path) in PAYLOAD.items():
        (tmp / key).write_bytes(path.read_bytes())
    ddf.write_text("\n".join([
        ".Set CabinetNameTemplate=files.cab", ".Set DiskDirectoryTemplate=.",
        ".Set Cabinet=ON", ".Set Compress=ON", ".Set CompressionType=MSZIP",
        ".Set MaxDiskSize=0", *PAYLOAD, ""
    ]), encoding="ascii")
    subprocess.run(["makecab", "/F", ddf.name], cwd=tmp, check=True, stdout=subprocess.DEVNULL)
    db = handle()
    call("MsiOpenDatabaseW", str(package), c.c_void_p(3), c.byref(db))

    def table(name, columns, types, keys, rows):
        lines = [columns.split(), types.split(), [name, *keys.split()], *rows]
        for row in rows:
            assert len(row) == len(lines[0]), name
        idt = tmp / (name + ".idt")
        idt.write_text("".join("\t".join(map(str, row)) + "\n" for row in lines), encoding="ascii")
        call("MsiDatabaseImportW", db, str(tmp), idt.name)

    try:
        summary = handle()
        call("MsiGetSummaryInformationW", db, None, 12, c.byref(summary))
        for pid, val in {2: "Installation Database", 3: "AgentDesk", 4: "AgentDesk",
                         7: "x64;1033", 9: "{" + str(uuid.uuid4()).upper() + "}",
                         14: 500, 15: 10, 18: "AgentDesk"}.items():
            if isinstance(val, str):
                call("MsiSummaryInfoSetPropertyW", summary, pid, 30, 0, None, val)
            else:
                call("MsiSummaryInfoSetPropertyW", summary, pid, 3, val, None, None)
        call("MsiSummaryInfoPersist", summary)
        call("MsiCloseHandle", summary)
        table("Property", "Property Value", "s72 l0", "Property", [
            ("ProductName", "AgentDesk"), ("ProductVersion", VERSION),
            ("ProductCode", "{" + str(uuid.uuid5(uuid.NAMESPACE_URL, "dev.agentdesk.desktop/" + VERSION)).upper() + "}"),
            ("UpgradeCode", "{B82CE202-896C-4313-A978-B37735A4C206}"),
            ("Manufacturer", "AgentDesk"), ("ProductLanguage", "1033"),
            ("INSTALLLEVEL", 1), ("ARPNOMODIFY", 1),
        ])
        table("Directory", "Directory Directory_Parent DefaultDir", "s72 S72 l255", "Directory", [
            ("TARGETDIR", "", "SourceDir"), ("LocalAppDataFolder", "TARGETDIR", "."),
            ("Programs", "LocalAppDataFolder", "Programs"),
            ("INSTALLDIR", "Programs", "AGENTD~1|AgentDesk"),
            ("ProgramMenuFolder", "TARGETDIR", "."),
            ("DesktopFolder", "TARGETDIR", "."),
        ])
        table("Component", "Component ComponentId Directory_ Attributes Condition KeyPath",
              "s72 S38 s72 i2 S255 S72", "Component", [
                  ("App", "{DE5F9E5E-A101-4F26-A449-86CB7F463FC8}", "INSTALLDIR", 260, "", "Installed"),
              ])
        table("Registry", "Registry Root Key Name Value Component_", "s72 i2 l255 L255 L0 s72", "Registry", [
            ("Installed", 1, r"Software\AgentDesk", "InstalledVersion", VERSION, "App")
        ])
        table("Feature", "Feature Feature_Parent Title Description Display Level Directory_ Attributes",
              "s38 S38 L64 L255 I2 i2 S72 i2", "Feature", [("Main", "", "AgentDesk", "", 1, 1, "INSTALLDIR", 0)])
        table("FeatureComponents", "Feature_ Component_", "s38 s72", "Feature_ Component_", [("Main", "App")])
        table("File", "File Component_ FileName FileSize Version Language Attributes Sequence",
              "s72 s72 l255 i4 S72 S20 I2 i4", "File", [
                  (key, "App", "AGENTD~1.EXE|agentdesk.exe" if key == "Program" else name,
                   path.stat().st_size, VERSION if key == "Program" else "", "", 512, i)
                  for i, (key, (name, path)) in enumerate(PAYLOAD.items(), 1)
              ])
        table("Media", "DiskId LastSequence DiskPrompt Cabinet VolumeLabel Source",
              "i2 i4 L64 S255 S32 S72", "DiskId", [(1, len(PAYLOAD), "", "#files.cab", "", "")])
        table("Shortcut", "Shortcut Directory_ Name Component_ Target Arguments Description Hotkey Icon_ IconIndex ShowCmd WkDir",
              "s72 s72 l128 s72 s72 S255 L255 I2 S72 I2 I2 S72", "Shortcut", [
                  ("Launch", "ProgramMenuFolder", "AGENTD~1|AgentDesk", "App", "[#Program]",
                   "", "AgentDesk", "", "", "", 1, "INSTALLDIR"),
                  ("Desktop", "DesktopFolder", "AGENTD~1|AgentDesk", "App", "[#Program]",
                   "", "AgentDesk", "", "", "", 1, "INSTALLDIR")
              ])
        table("RemoveFile", "FileKey Component_ FileName DirProperty InstallMode", "s72 s72 L255 s72 i2",
              "FileKey", [("AppFolder", "App", "", "INSTALLDIR", 2)])
        actions = [
            ("LaunchConditions", 100), ("CostInitialize", 800), ("FileCost", 900), ("CostFinalize", 1000),
            ("InstallValidate", 1400), ("InstallInitialize", 1500), ("ProcessComponents", 1600),
            ("UnpublishFeatures", 1800), ("RemoveRegistryValues", 2600), ("RemoveShortcuts", 3200),
            ("RemoveFiles", 3500), ("RemoveFolders", 3600), ("InstallFiles", 4000),
            ("CreateShortcuts", 4500), ("WriteRegistryValues", 5000), ("RegisterUser", 6000),
            ("RegisterProduct", 6100), ("PublishFeatures", 6300), ("PublishProduct", 6400),
            ("InstallFinalize", 6600),
        ]
        table("LaunchCondition", "Condition Description", "s255 l255", "Condition",
              [("Installed OR VersionNT64", "AgentDesk requires 64-bit Windows.")])
        table("InstallExecuteSequence", "Action Condition Sequence", "s72 S255 I2", "Action",
              [(action, "", seq) for action, seq in actions])
        view = handle()
        call("MsiDatabaseOpenViewW", db, "INSERT INTO `_Streams` (`Name`,`Data`) VALUES (?, ?)", c.byref(view))
        rec = msi.MsiCreateRecord(2)
        call("MsiRecordSetStringW", rec, 1, "files.cab")
        call("MsiRecordSetStreamW", rec, 2, str(tmp / "files.cab"))
        call("MsiViewExecute", view, rec)
        call("MsiCloseHandle", rec)
        call("MsiCloseHandle", view)
        call("MsiDatabaseCommit", db)
    finally:
        call("MsiCloseHandle", db)


def build_setup(package, setup):
    compiler = Path(os.environ["SystemRoot"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
    with tempfile.TemporaryDirectory(dir=setup.parent) as folder:
        temp = Path(folder)
        version = temp / "version.cs"
        version.write_text(f'[assembly: System.Reflection.AssemblyVersion("{VERSION}.0")]\n'
                           f'[assembly: System.Reflection.AssemblyInformationalVersion("{VERSION}")]\n',
                           encoding="ascii")
        output = temp / setup.name
        subprocess.run([str(compiler), "/nologo", "/target:winexe", "/platform:x64",
                        "/optimize+", "/codepage:65001", "/reference:System.Windows.Forms.dll",
                        f"/win32icon:{ROOT / 'src-tauri/icons/icon.ico'}", f"/out:{output}",
                        f"/resource:{package},AgentDesk.msi", str(version), str(ROOT / "scripts/Setup.cs")],
                       check=True, cwd=temp)
        output.replace(setup)


def check_shortcuts(db):
    expected = {"DesktopFolder", "ProgramMenuFolder"}
    view = handle()
    call("MsiDatabaseOpenViewW", db,
         "SELECT `Directory_`,`Target`,`WkDir` FROM `Shortcut`", c.byref(view))
    call("MsiViewExecute", view, 0)
    try:
        rec = handle()
        while True:
            status = msi.MsiViewFetch(view, c.byref(rec))
            if status == 259:  # ERROR_NO_MORE_ITEMS
                break
            if status:
                raise OSError(status, c.FormatError(status))
            fields = []
            try:
                for index in range(1, 4):
                    buf = c.create_unicode_buffer(256)
                    size = c.c_uint(len(buf))
                    call("MsiRecordGetStringW", rec, index, buf, c.byref(size))
                    fields.append(buf.value)
            finally:
                call("MsiCloseHandle", rec)
            if fields[1:] != ["[#Program]", "INSTALLDIR"] or fields[0] not in expected:
                raise ValueError(f"Unexpected shortcut: {fields}")
            expected.remove(fields[0])
        if expected:
            raise ValueError(f"Missing shortcuts: {expected}")
        print("verified desktop and Start menu shortcuts")
    finally:
        call("MsiCloseHandle", view)


def verify(package):
    """Read the embedded cabinet back without running the installer."""
    db = handle()
    call("MsiOpenDatabaseW", str(package), None, c.byref(db))
    try:
        check_shortcuts(db)
        view = handle()
        call("MsiDatabaseOpenViewW", db, "SELECT `Data` FROM `_Streams` WHERE `Name`='files.cab'", c.byref(view))
        call("MsiViewExecute", view, 0)
        rec = handle()
        call("MsiViewFetch", view, c.byref(rec))
        with tempfile.TemporaryDirectory(dir=package.parent) as folder:
            tmp = Path(folder)
            buffer = c.create_string_buffer(65536)
            with (tmp / "files.cab").open("wb") as stream:
                while True:
                    n = c.c_uint(len(buffer))
                    call("MsiRecordReadStream", rec, 1, buffer, c.byref(n))
                    if not n.value:
                        break
                    stream.write(buffer.raw[:n.value])
            subprocess.run(["expand.exe", "files.cab", "-F:*", "."], cwd=tmp,
                           check=True, stdout=subprocess.DEVNULL)
            for key, (name, original) in PAYLOAD.items():
                if (tmp / key).read_bytes() != original.read_bytes():
                    raise ValueError(f"MSI contents differ: {name}")
                print("verified", name)
        call("MsiCloseHandle", rec)
        call("MsiCloseHandle", view)
    finally:
        call("MsiCloseHandle", db)


if __name__ == "__main__":
    output = ROOT / "target/trial"
    output.mkdir(exist_ok=True)
    dest = output / (NAME + ".msi")
    setup = output / (NAME + "-Setup.exe")
    if sys.argv[1:] in (["--verify"], ["--kit"]):
        verify(dest)
        if hashlib.sha256(dest.read_bytes()).hexdigest() != dest.with_suffix(".msi.sha256").read_text().split()[0]:
            raise ValueError("MSI checksum mismatch")
        if dest.read_bytes() not in setup.read_bytes():
            raise ValueError("Installer payload mismatch")
        if hashlib.sha256(setup.read_bytes()).hexdigest() != setup.with_suffix(".exe.sha256").read_text().split()[0]:
            raise ValueError("Setup checksum mismatch")
        if sys.argv[1] == "--verify":
            sys.exit(0)
    elif sys.argv[1:]:
        sys.exit("usage: build-msi.py [--verify | --kit]")
    else:
        PAYLOAD["Notices"][1].write_text(notices(), encoding="utf-8")
        with tempfile.TemporaryDirectory(dir=output) as folder:
            package = Path(folder) / dest.name
            build(Path(folder), package)
            verify(package)
            package.replace(dest)
        checksum = hashlib.sha256(dest.read_bytes()).hexdigest()
        dest.with_suffix(".msi.sha256").write_text(f"{checksum}  {dest.name}\n", encoding="ascii")
        print(dest, checksum)
        build_setup(dest, setup)
        if dest.read_bytes() not in setup.read_bytes():
            raise ValueError("Installer payload mismatch")
        checksum = hashlib.sha256(setup.read_bytes()).hexdigest()
        setup.with_suffix(".exe.sha256").write_text(f"{checksum}  {setup.name}\n", encoding="ascii")
        print(setup, checksum)
    kit = output / (NAME + "-trial.zip")
    with zipfile.ZipFile(kit, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for item in [setup, setup.with_suffix(".exe.sha256"), ROOT / "docs/trial/README.txt",
                     ROOT / "docs/trial/tasks.md", ROOT / "docs/trial/feedback.md"]:
            archive.write(item, item.name)
    print(kit)
