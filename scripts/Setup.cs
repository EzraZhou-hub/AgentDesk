// Build with the Windows .NET Framework compiler. Windows Installer owns
// the application files, shortcut registration, upgrades and uninstall.
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Windows.Forms;

[assembly: AssemblyTitle("AgentDesk Setup")]
[assembly: AssemblyProduct("AgentDesk")]

internal static class Setup
{
    private const string Title = "AgentDesk 安装程序";

    [STAThread]
    private static int Main(string[] args)
    {
        bool quiet = args.Length == 1 && args[0] == "/quiet";
        if (args.Length != 0 && !quiet) return 87;
        Application.EnableVisualStyles();
        if (!quiet && MessageBox.Show(
            "即将为当前用户安装 AgentDesk " + Application.ProductVersion +
            "。\n\n安装程序会升级旧版，保留用户数据，并在桌面和开始菜单创建快捷方式。\n请先关闭正在运行的 AgentDesk。\n\n继续安装吗？",
            Title, MessageBoxButtons.OKCancel, MessageBoxIcon.Information) != DialogResult.OK)
            return 1602;

        string dir = Path.Combine(Path.GetTempPath(), "AgentDesk-" + Guid.NewGuid().ToString("N"));
        string package = Path.Combine(dir, "AgentDesk.msi");
        try
        {
            Directory.CreateDirectory(dir);
            using (Stream input = Assembly.GetExecutingAssembly().GetManifestResourceStream("AgentDesk.msi"))
            using (var output = new FileStream(package, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                input.CopyTo(output);

            var start = new ProcessStartInfo {
                FileName = Path.Combine(Environment.SystemDirectory, "msiexec.exe"),
                WorkingDirectory = dir,
                Arguments = "/i \"" + package + "\" /norestart " + (quiet ? "/qn" : "/passive"),
                UseShellExecute = false
            };
            using (Process installer = Process.Start(start))
            {
                installer.WaitForExit();
                int code = installer.ExitCode;
                if (quiet || code == 1602) return code;
                if (code == 0 || code == 3010)
                    MessageBox.Show(code == 0 ? "安装完成。可以从桌面或开始菜单打开 AgentDesk。" :
                        "安装完成。请重启 Windows 后打开 AgentDesk。", Title,
                        MessageBoxButtons.OK, MessageBoxIcon.Information);
                else if (code == 1638)
                    MessageBox.Show("Windows 检测到已安装的版本，无法覆盖安装（1638）。请使用版本号更高的安装包。",
                        Title, MessageBoxButtons.OK, MessageBoxIcon.Warning);
                else
                    MessageBox.Show("安装失败，Windows Installer 错误代码 " + code +
                        "。\n请关闭 AgentDesk，检查是否安装了更新版本后再试。",
                        Title, MessageBoxButtons.OK, MessageBoxIcon.Error);
                return code;
            }
        }
        catch (Exception error)
        {
            if (!quiet) MessageBox.Show(error.Message, Title, MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1603;
        }
        finally
        {
            try
            {
                File.Delete(package);
                Directory.Delete(dir, false);
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }
}
