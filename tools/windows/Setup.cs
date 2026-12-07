using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Windows.Forms;

internal static class Setup {
    [STAThread]
    private static int Main(string[] args) {
        bool verify = args.Length == 1 && args[0] == "--verify";
        string scratch = Path.Combine(Path.GetTempPath(), "FkcRS-Setup-" + Guid.NewGuid().ToString("N"));
        try {
            if (!Environment.Is64BitOperatingSystem) throw new Exception("Требуется 64-разрядная Windows 10 или 11.");
            Directory.CreateDirectory(scratch);
            using (Stream stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("Payload.zip")) {
                using (ZipArchive archive = new ZipArchive(stream, ZipArchiveMode.Read)) {
                    archive.ExtractToDirectory(scratch);
                }
            }
            string shell = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), @"WindowsPowerShell\v1.0\powershell.exe");
            string script = Path.Combine(scratch, "Install-F_ckCensor.ps1");
            ProcessStartInfo start = new ProcessStartInfo(shell,
                "-NoProfile -STA -ExecutionPolicy Bypass -File \"" + script + "\"" + (verify ? " -Mode Verify" : ""));
            start.UseShellExecute = false;
            start.CreateNoWindow = true;
            using (Process child = Process.Start(start)) {
                child.WaitForExit();
                return child.ExitCode;
            }
        } catch (Exception e) {
            if (verify) Console.Error.WriteLine(e.Message);
            else MessageBox.Show(e.Message, "F_ckCensor — ошибка", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        } finally {
            // Удаляется только созданная этим запуском папка с уникальным именем.
            string temp = Path.GetFullPath(Path.GetTempPath()).TrimEnd(Path.DirectorySeparatorChar) + Path.DirectorySeparatorChar;
            if (Path.GetFullPath(scratch).StartsWith(temp, StringComparison.OrdinalIgnoreCase) &&
                Path.GetFileName(scratch).StartsWith("FkcRS-Setup-", StringComparison.Ordinal)) {
                try { Directory.Delete(scratch, true); } catch { }
            }
        }
    }
}
