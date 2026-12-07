using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Windows.Forms;

internal static class Setup {
    private static string Quote(string value) { return "\"" + value + "\""; }
    private static string Run(string scratch, string mode, string target, bool shortcut) {
        string shell = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), @"WindowsPowerShell\v1.0\powershell.exe");
        string arguments = "-NoProfile -ExecutionPolicy Bypass -File " + Quote(Path.Combine(scratch, "Install-F_ckCensor.ps1")) + " -Mode " + mode;
        if (target != null) arguments += " -TargetPath " + Quote(target);
        if (shortcut) arguments += " -CreateShortcut";
        ProcessStartInfo start = new ProcessStartInfo(shell, arguments);
        start.UseShellExecute = false;
        start.CreateNoWindow = true;
        start.RedirectStandardOutput = true;
        start.RedirectStandardError = true;
        start.StandardOutputEncoding = System.Text.Encoding.UTF8;
        start.StandardErrorEncoding = System.Text.Encoding.UTF8;
        using (Process child = Process.Start(start)) {
            string output = child.StandardOutput.ReadToEnd();
            string error = child.StandardError.ReadToEnd();
            child.WaitForExit();
            if (child.ExitCode != 0) throw new Exception(error.Length > 0 ? error.Trim() : "Операция завершилась с ошибкой.");
            return output.Trim();
        }
    }
    private static Button Button(Form form, string text, int x, int width) {
        Button button = new Button();
        button.Text = text;
        button.SetBounds(x, 166, width, 44);
        form.Controls.Add(button);
        return button;
    }
    private static void ShowInstaller(string scratch, string version) {
        Application.EnableVisualStyles();
        using (Form form = new Form()) {
            form.Text = "F_ckCensor для Яндекс Музыки RS";
            form.Font = new Font("Segoe UI", 10);
            form.AutoScaleMode = AutoScaleMode.Font;
            form.ClientSize = new Size(660, 350);
            form.StartPosition = FormStartPosition.CenterScreen;
            form.FormBorderStyle = FormBorderStyle.FixedDialog;
            form.MaximizeBox = false;
            form.Icon = Icon.ExtractAssociatedIcon(Assembly.GetExecutingAssembly().Location);
            Label heading = new Label();
            heading.SetBounds(22, 18, 616, 80);
            heading.Text = "Яндекс Музыка RS — F_ckCensor " + version + "\r\nЗакройте клиент, включая значок в трее.\r\nВход и настройки сохраняются. Официальное приложение не поддерживается.";
            form.Controls.Add(heading);
            TextBox path = new TextBox();
            path.SetBounds(22, 112, 616, 28);
            path.ReadOnly = true;
            path.Text = "Файл RS можно выбрать кнопкой «Заменить».";
            try {
                string found = Run(scratch, "Find", null, false).Split(new char[] {'\r','\n'}, StringSplitOptions.RemoveEmptyEntries)[0];
                if (found.Length > 0) path.Text = found;
            } catch { }
            form.Controls.Add(path);
            Label status = new Label();
            status.SetBounds(22, 234, 616, 96);
            status.Text = "При замене первая резервная копия остаётся рядом с exe. Кнопка «Восстановить» возвращает этот файл. Для папки Program Files могут потребоваться права администратора.";
            form.Controls.Add(status);
            Button install = Button(form, "Установить рядом", 22, 190);
            Button replace = Button(form, "Заменить файл RS…", 234, 192);
            Button restore = Button(form, "Восстановить…", 448, 190);
            install.Click += delegate {
                try {
                    form.UseWaitCursor = true;
                    string target = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Programs\YamusicRS-F_ckCensor\yamusic-rs.exe");
                    Run(scratch, "Install", target, true);
                    path.Text = target;
                    status.Text = "Установлено. Приложение доступно в меню «Пуск». Обычный клиент сохранён.";
                } catch (Exception e) { MessageBox.Show(form, e.Message, "Установка остановлена", MessageBoxButtons.OK, MessageBoxIcon.Error); }
                finally { form.UseWaitCursor = false; }
            };
            Action<bool> choose = delegate(bool rollback) {
                using (OpenFileDialog dialog = new OpenFileDialog()) {
                    dialog.Filter = "Яндекс Музыка RS (*.exe)|*.exe";
                    dialog.Title = "Выберите исполняемый файл Яндекс Музыки RS";
                    string downloads = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Downloads");
                    if (Directory.Exists(downloads)) dialog.InitialDirectory = downloads;
                    if (File.Exists(path.Text)) dialog.FileName = path.Text;
                    if (dialog.ShowDialog(form) != DialogResult.OK) return;
                    string target = dialog.FileName;
                    string question = rollback ? "Вернуть файл из первой резервной копии?" : "Заменить выбранный файл сборкой F_ckCensor? Первая резервная копия будет сохранена.";
                    if (MessageBox.Show(form, question + "\r\n" + target, "Подтверждение", MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes) return;
                    try {
                        form.UseWaitCursor = true;
                        Run(scratch, rollback ? "Restore" : "Replace", target, false);
                        path.Text = target;
                        status.Text = rollback ? "Предыдущий файл восстановлен. Вход и настройки сохранены." : "Готово. Запускайте RS прежним ярлыком. Резервная копия сохранена рядом с exe.";
                    } catch (Exception e) { MessageBox.Show(form, e.Message, "Операция остановлена", MessageBoxButtons.OK, MessageBoxIcon.Error); }
                    finally { form.UseWaitCursor = false; }
                }
            };
            replace.Click += delegate { choose(false); };
            restore.Click += delegate { choose(true); };
            Application.Run(form);
        }
    }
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
            string version = Run(scratch, "Verify", null, false);
            if (!verify) ShowInstaller(scratch, version);
            return 0;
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
