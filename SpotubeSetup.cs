using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

[assembly: AssemblyTitle("Sora Setup")]
[assembly: AssemblyDescription("Trình cài đặt Sora Music Player")]
[assembly: AssemblyProduct("Sora")]
[assembly: AssemblyCompany("Sora")]
[assembly: AssemblyVersion("1.7.0.0")]
[assembly: AssemblyFileVersion("1.7.0.0")]

static class SoraSetup {
    [DllImport("dwmapi.dll")]
    static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

    [DllImport("user32.dll")]
    static extern bool SetProcessDPIAware();

    static string GetEmbeddedVersion() {
        try {
            Assembly asm = Assembly.GetExecutingAssembly();
            using (Stream s = asm.GetManifestResourceStream("version.json")) {
                if (s != null) {
                    using (StreamReader sr = new StreamReader(s, Encoding.UTF8)) {
                        string txt = sr.ReadToEnd();
                        int idx = txt.IndexOf("\"version\"", StringComparison.OrdinalIgnoreCase);
                        if (idx >= 0) {
                            int q1 = txt.IndexOf('"', txt.IndexOf(':', idx) + 1);
                            int q2 = txt.IndexOf('"', q1 + 1);
                            if (q1 > 0 && q2 > q1) return txt.Substring(q1 + 1, q2 - q1 - 1).Trim();
                        }
                    }
                }
            }
        } catch {}
        return "1.6.1";
    }

    static Image LoadEmbeddedLogo() {
        try {
            Assembly asm = Assembly.GetExecutingAssembly();
            using (Stream s = asm.GetManifestResourceStream("sora_logo.png")) {
                if (s != null) return Image.FromStream(s);
            }
        } catch {}
        return null;
    }

    static void KillTargetProcesses(string targetDir, int waitPid) {
        if (waitPid > 0) {
            try {
                Process p = Process.GetProcessById(waitPid);
                if (!p.HasExited) p.WaitForExit(9000);
            } catch {}
        }
        string fullTarget = Path.GetFullPath(targetDir).TrimEnd('\\') + "\\";
        string[] names = new[] { "Sora", "Spotube", "pythonw", "python" };
        foreach (string n in names) {
            try {
                foreach (Process proc in Process.GetProcessesByName(n)) {
                    try {
                        if (proc.Id == Process.GetCurrentProcess().Id) continue;
                        string exePath = proc.MainModule != null ? proc.MainModule.FileName : "";
                        if (!string.IsNullOrEmpty(exePath) &&
                            exePath.StartsWith(fullTarget, StringComparison.OrdinalIgnoreCase)) {
                            proc.Kill();
                            proc.WaitForExit(3000);
                        }
                    } catch {}
                }
            } catch {}
        }
    }

    static void CreateShortcut(string lnkPath, string targetExe, string workDir, string description) {
        try {
            string parent = Path.GetDirectoryName(lnkPath);
            if (!string.IsNullOrEmpty(parent)) Directory.CreateDirectory(parent);
            Type shellType = Type.GetTypeFromProgID("WScript.Shell");
            if (shellType == null) return;
            object shell = Activator.CreateInstance(shellType);
            object sc = shellType.InvokeMember("CreateShortcut", BindingFlags.InvokeMethod, null, shell, new object[] { lnkPath });
            Type scType = sc.GetType();
            scType.InvokeMember("TargetPath", BindingFlags.SetProperty, null, sc, new object[] { targetExe });
            scType.InvokeMember("WorkingDirectory", BindingFlags.SetProperty, null, sc, new object[] { workDir });
            scType.InvokeMember("IconLocation", BindingFlags.SetProperty, null, sc, new object[] { targetExe + ",0" });
            scType.InvokeMember("Description", BindingFlags.SetProperty, null, sc, new object[] { description });
            scType.InvokeMember("Save", BindingFlags.InvokeMethod, null, sc, null);
        } catch {}
    }

    static string GetStartMenuDir() {
        return Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.Programs),
            "Sora"
        );
    }

    static string GetDesktopShortcutPath() {
        return Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
            "Sora.lnk"
        );
    }

    static void RegisterUninstall(string targetDir, string version, long totalBytes) {
        try {
            string uninstExe = Path.Combine(targetDir, "Uninstall.exe");
            string selfExe = Assembly.GetExecutingAssembly().Location;
            if (!string.IsNullOrEmpty(selfExe) && File.Exists(selfExe) &&
                !string.Equals(Path.GetFullPath(selfExe), Path.GetFullPath(uninstExe), StringComparison.OrdinalIgnoreCase)) {
                File.Copy(selfExe, uninstExe, true);
            }
            string soraExe = Path.Combine(targetDir, "Sora.exe");
            if (!File.Exists(soraExe)) soraExe = Path.Combine(targetDir, "Spotube.exe");
            using (RegistryKey key = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sora")) {
                if (key == null) return;
                key.SetValue("DisplayName", "Sora", RegistryValueKind.String);
                key.SetValue("DisplayVersion", version, RegistryValueKind.String);
                key.SetValue("Publisher", "Sora", RegistryValueKind.String);
                key.SetValue("DisplayIcon", soraExe + ",0", RegistryValueKind.String);
                key.SetValue("InstallLocation", targetDir, RegistryValueKind.String);
                key.SetValue("UninstallString", "\"" + uninstExe + "\" --uninstall --dir=\"" + targetDir + "\"", RegistryValueKind.String);
                key.SetValue("EstimatedSize", (int)Math.Max(1024, totalBytes / 1024), RegistryValueKind.DWord);
                key.SetValue("NoModify", 1, RegistryValueKind.DWord);
                key.SetValue("NoRepair", 1, RegistryValueKind.DWord);
            }
        } catch {}
    }

    static void PerformInstall(
        string targetDir,
        bool makeDesktop,
        bool makeStartMenu,
        int waitPid,
        Action<int, string> onProgress
    ) {
        if (onProgress != null) onProgress(4, "Đang kiểm tra tiến trình Sora cũ...");
        KillTargetProcesses(targetDir, waitPid);
        Directory.CreateDirectory(targetDir);
        Directory.CreateDirectory(Path.Combine(targetDir, "data"));

        Assembly asm = Assembly.GetExecutingAssembly();
        long extractedBytes = 0;
        using (Stream payload = asm.GetManifestResourceStream("Sora_Payload.zip")) {
            if (payload == null) throw new Exception("Thiếu dữ liệu Sora_Payload.zip trong file cài đặt.");
            using (ZipArchive zip = new ZipArchive(payload, ZipArchiveMode.Read)) {
                int total = Math.Max(1, zip.Entries.Count);
                int done = 0;
                foreach (ZipArchiveEntry entry in zip.Entries) {
                    string rel = entry.FullName.Replace('/', '\\').TrimStart('\\');
                    if (string.IsNullOrEmpty(rel)) {
                        done++;
                        continue;
                    }
                    // Preserve user data/ unconditionally on upgrades!
                    if (rel.StartsWith("data\\", StringComparison.OrdinalIgnoreCase) ||
                        string.Equals(rel, "data", StringComparison.OrdinalIgnoreCase)) {
                        done++;
                        continue;
                    }
                    string destPath = Path.GetFullPath(Path.Combine(targetDir, rel));
                    string rootFull = Path.GetFullPath(targetDir).TrimEnd('\\') + "\\";
                    if (!destPath.StartsWith(rootFull, StringComparison.OrdinalIgnoreCase)) {
                        done++;
                        continue;
                    }
                    if (entry.FullName.EndsWith("/") || string.IsNullOrEmpty(entry.Name)) {
                        Directory.CreateDirectory(destPath);
                    } else {
                        string dirName = Path.GetDirectoryName(destPath);
                        if (!string.IsNullOrEmpty(dirName)) Directory.CreateDirectory(dirName);
                        entry.ExtractToFile(destPath, true);
                        extractedBytes += entry.Length;
                    }
                    done++;
                    if (onProgress != null && (done % 45 == 0 || done == total)) {
                        int pct = 8 + (int)((done * 82.0) / total);
                        onProgress(Math.Min(90, pct), string.Format("Đang cài đặt ({0}/{1} tệp)...", done, total));
                    }
                }
            }
        }

        if (onProgress != null) onProgress(93, "Đang tạo Shortcut & đăng ký ứng dụng...");
        string soraExe = Path.Combine(targetDir, "Sora.exe");
        if (!File.Exists(soraExe)) soraExe = Path.Combine(targetDir, "Spotube.exe");
        if (makeDesktop) {
            CreateShortcut(GetDesktopShortcutPath(), soraExe, targetDir, "Sora - Music Player");
            try {
                string oldDesk = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "Spotube.lnk");
                if (File.Exists(oldDesk)) File.Delete(oldDesk);
            } catch {}
        }
        if (makeStartMenu) {
            string smDir = GetStartMenuDir();
            CreateShortcut(Path.Combine(smDir, "Sora.lnk"), soraExe, targetDir, "Sora - Music Player");
            string uninstExe = Path.Combine(targetDir, "Uninstall.exe");
            CreateShortcut(Path.Combine(smDir, "Uninstall Sora.lnk"), uninstExe, targetDir, "Gỡ cài đặt Sora");
            try {
                string oldSm = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "Spotube");
                if (Directory.Exists(oldSm)) Directory.Delete(oldSm, true);
            } catch {}
        }
        RegisterUninstall(targetDir, GetEmbeddedVersion(), Math.Max(extractedBytes, 60L * 1024 * 1024));
        if (onProgress != null) onProgress(100, "Cài đặt hoàn tất!");
    }

    static void PerformUninstall(string targetDir, bool silent) {
        if (!silent) {
            DialogResult res = MessageBox.Show(
                "Bạn có chắc chắn muốn gỡ cài đặt Sora khỏi:\n" + targetDir + " ?",
                "Gỡ cài đặt Sora",
                MessageBoxButtons.YesNo,
                MessageBoxIcon.Question
            );
            if (res != DialogResult.Yes) return;
        }
        KillTargetProcesses(targetDir, 0);
        try {
            string desktopLnk = GetDesktopShortcutPath();
            if (File.Exists(desktopLnk)) File.Delete(desktopLnk);
        } catch {}
        try {
            string smDir = GetStartMenuDir();
            if (Directory.Exists(smDir)) Directory.Delete(smDir, true);
        } catch {}
        try {
            Registry.CurrentUser.DeleteSubKeyTree(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sora", false);
            Registry.CurrentUser.DeleteSubKeyTree(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\SpotubeVibe", false);
        } catch {}
        if (!string.IsNullOrEmpty(targetDir) && Directory.Exists(targetDir)) {
            string quoted = targetDir.TrimEnd('\\');
            Process.Start(new ProcessStartInfo {
                FileName = "cmd.exe",
                Arguments = "/c ping -n 2 127.0.0.1 >nul & rmdir /s /q \"" + quoted + "\"",
                CreateNoWindow = true,
                UseShellExecute = false,
                WindowStyle = ProcessWindowStyle.Hidden
            });
        }
        if (!silent) {
            MessageBox.Show("Đã gỡ cài đặt Sora sạch sẽ.", "Sora", MessageBoxButtons.OK, MessageBoxIcon.Information);
        }
    }

    static void LaunchInstalledApp(string targetDir) {
        string soraExe = Path.Combine(targetDir, "Sora.exe");
        if (!File.Exists(soraExe)) soraExe = Path.Combine(targetDir, "Spotube.exe");
        if (File.Exists(soraExe)) {
            Process.Start(new ProcessStartInfo {
                FileName = soraExe,
                WorkingDirectory = targetDir,
                UseShellExecute = true
            });
        }
    }

    class InstallerForm : Form {
        TextBox _dirBox;
        CheckBox _chkDesktop;
        CheckBox _chkStartMenu;
        CheckBox _chkLaunch;
        Button _btnInstall;
        Button _btnBrowse;
        Label _lblStatus;
        Panel _barFill;
        Panel _barTrack;
        int _progressPct = 0;

        public InstallerForm(string defaultDir, string version) {
            Text = "Cài đặt Sora v" + version;
            FormBorderStyle = FormBorderStyle.FixedSingle;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            ClientSize = new Size(540, 398);
            BackColor = Color.FromArgb(14, 16, 22);
            ForeColor = Color.FromArgb(245, 246, 250);
            Font = new Font("Segoe UI", 9.5f);
            try { Icon = Icon.ExtractAssociatedIcon(Assembly.GetExecutingAssembly().Location); } catch {}

            HandleCreated += (s, e) => {
                try {
                    int dark = 1;
                    DwmSetWindowAttribute(Handle, 20, ref dark, sizeof(int));
                } catch {}
            };

            PictureBox pic = new PictureBox {
                Location = new Point(28, 26),
                Size = new Size(64, 64),
                SizeMode = PictureBoxSizeMode.Zoom,
                BackColor = Color.Transparent,
                Image = LoadEmbeddedLogo()
            };
            Controls.Add(pic);

            Label lblTitle = new Label {
                Text = "Sora  •  v" + version,
                Location = new Point(106, 28),
                AutoSize = true,
                Font = new Font("Segoe UI", 16f, FontStyle.Bold),
                ForeColor = Color.White
            };
            Controls.Add(lblTitle);

            Label lblSub = new Label {
                Text = "YouTube Music Desktop Player, Synced Lyrics & Anime Themes",
                UseMnemonic = false,
                Location = new Point(108, 62),
                AutoSize = true,
                Font = new Font("Segoe UI", 9.5f),
                ForeColor = Color.FromArgb(165, 174, 196)
            };
            Controls.Add(lblSub);

            Panel divider = new Panel {
                Location = new Point(28, 108),
                Size = new Size(484, 1),
                BackColor = Color.FromArgb(38, 42, 56)
            };
            Controls.Add(divider);

            Label lblFolder = new Label {
                Text = "Thư mục cài đặt (không cần quyền Admin):",
                Location = new Point(28, 124),
                AutoSize = true,
                ForeColor = Color.FromArgb(204, 210, 226)
            };
            Controls.Add(lblFolder);

            _dirBox = new TextBox {
                Text = defaultDir,
                Location = new Point(28, 150),
                Size = new Size(392, 28),
                BackColor = Color.FromArgb(24, 27, 37),
                ForeColor = Color.White,
                BorderStyle = BorderStyle.FixedSingle,
                Font = new Font("Segoe UI", 9.5f)
            };
            Controls.Add(_dirBox);

            _btnBrowse = new Button {
                Text = "Chọn...",
                Location = new Point(428, 149),
                Size = new Size(84, 29),
                FlatStyle = FlatStyle.Flat,
                BackColor = Color.FromArgb(32, 36, 48),
                ForeColor = Color.White,
                Cursor = Cursors.Hand
            };
            _btnBrowse.FlatAppearance.BorderColor = Color.FromArgb(58, 65, 86);
            _btnBrowse.Click += (s, e) => {
                using (FolderBrowserDialog fbd = new FolderBrowserDialog()) {
                    fbd.SelectedPath = _dirBox.Text;
                    if (fbd.ShowDialog(this) == DialogResult.OK && !string.IsNullOrWhiteSpace(fbd.SelectedPath)) {
                        string sel = fbd.SelectedPath;
                        if (!sel.EndsWith("Sora", StringComparison.OrdinalIgnoreCase)) {
                            sel = Path.Combine(sel, "Sora");
                        }
                        _dirBox.Text = sel;
                    }
                }
            };
            Controls.Add(_btnBrowse);

            _chkDesktop = new CheckBox {
                Text = "Tạo biểu tượng (Shortcut) trên màn hình Desktop",
                Location = new Point(28, 196),
                AutoSize = true,
                Checked = true,
                ForeColor = Color.FromArgb(224, 228, 240)
            };
            Controls.Add(_chkDesktop);

            _chkStartMenu = new CheckBox {
                Text = "Thêm vào Windows Start Menu & trình gỡ cài đặt Settings",
                UseMnemonic = false,
                Location = new Point(28, 224),
                AutoSize = true,
                Checked = true,
                ForeColor = Color.FromArgb(224, 228, 240)
            };
            Controls.Add(_chkStartMenu);

            _chkLaunch = new CheckBox {
                Text = "Mở Sora ngay sau khi cài đặt xong",
                Location = new Point(28, 252),
                AutoSize = true,
                Checked = true,
                ForeColor = Color.FromArgb(224, 228, 240)
            };
            Controls.Add(_chkLaunch);

            _lblStatus = new Label {
                Text = "Sẵn sàng cài đặt (~24 MB gọn nhẹ, tự động cập nhật về sau).",
                Location = new Point(28, 290),
                Size = new Size(484, 20),
                ForeColor = Color.FromArgb(165, 174, 196)
            };
            Controls.Add(_lblStatus);

            _barTrack = new Panel {
                Location = new Point(28, 316),
                Size = new Size(484, 8),
                BackColor = Color.FromArgb(28, 32, 44)
            };
            _barFill = new Panel {
                Location = new Point(0, 0),
                Size = new Size(0, 8),
                BackColor = Color.FromArgb(244, 114, 182)
            };
            _barFill.Paint += (s, e) => {
                if (_barFill.Width <= 0) return;
                using (LinearGradientBrush br = new LinearGradientBrush(
                    new Rectangle(0, 0, Math.Max(1, _barFill.Width), _barFill.Height),
                    Color.FromArgb(244, 114, 182),
                    Color.FromArgb(167, 139, 250),
                    0f
                )) {
                    e.Graphics.FillRectangle(br, 0, 0, _barFill.Width, _barFill.Height);
                }
            };
            _barTrack.Controls.Add(_barFill);
            Controls.Add(_barTrack);

            _btnInstall = new Button {
                Text = "Cài đặt Sora",
                Location = new Point(352, 342),
                Size = new Size(160, 38),
                FlatStyle = FlatStyle.Flat,
                Font = new Font("Segoe UI", 10f, FontStyle.Bold),
                BackColor = Color.FromArgb(244, 114, 182),
                ForeColor = Color.FromArgb(14, 16, 22),
                Cursor = Cursors.Hand
            };
            _btnInstall.FlatAppearance.BorderSize = 0;
            _btnInstall.Click += OnInstallClick;
            Controls.Add(_btnInstall);

            Shown += (s, e) => {
                _dirBox.SelectionLength = 0;
                _btnInstall.Focus();
            };
        }

        void UpdateUiProgress(int pct, string text) {
            if (IsDisposed) return;
            BeginInvoke((Action)(() => {
                _progressPct = Math.Max(0, Math.Min(100, pct));
                _barFill.Width = (int)(_barTrack.Width * (_progressPct / 100.0));
                _barFill.Invalidate();
                _lblStatus.Text = text;
            }));
        }

        void OnInstallClick(object sender, EventArgs e) {
            string target = (_dirBox.Text ?? "").Trim();
            if (string.IsNullOrEmpty(target)) {
                MessageBox.Show("Vui lòng chọn thư mục cài đặt.", "Sora", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return;
            }
            bool mkDesktop = _chkDesktop.Checked;
            bool mkStart = _chkStartMenu.Checked;
            bool launchNow = _chkLaunch.Checked;

            _btnInstall.Enabled = false;
            _btnBrowse.Enabled = false;
            _dirBox.Enabled = false;
            _chkDesktop.Enabled = false;
            _chkStartMenu.Enabled = false;
            _chkLaunch.Enabled = false;
            _btnInstall.Text = "Đang cài đặt...";

            Thread t = new Thread(() => {
                try {
                    PerformInstall(target, mkDesktop, mkStart, 0, UpdateUiProgress);
                    BeginInvoke((Action)(() => {
                        if (launchNow) {
                            LaunchInstalledApp(target);
                        } else {
                            MessageBox.Show("Đã cài đặt Sora thành công!", "Sora", MessageBoxButtons.OK, MessageBoxIcon.Information);
                        }
                        Close();
                    }));
                } catch (Exception ex) {
                    BeginInvoke((Action)(() => {
                        MessageBox.Show("Lỗi khi cài đặt:\n" + ex.Message, "Sora", MessageBoxButtons.OK, MessageBoxIcon.Error);
                        _btnInstall.Enabled = true;
                        _btnBrowse.Enabled = true;
                        _dirBox.Enabled = true;
                        _btnInstall.Text = "Thử lại";
                    }));
                }
            });
            t.IsBackground = true;
            t.Start();
        }
    }

    [STAThread]
    static int Main(string[] args) {
        try { SetProcessDPIAware(); } catch {}
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        bool silent = false;
        bool uninstall = false;
        bool relaunch = false;
        int waitPid = 0;
        string defaultDir = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "Sora"
        );
        string dirArg = "";

        foreach (string a in args) {
            if (string.Equals(a, "--silent", StringComparison.OrdinalIgnoreCase)) silent = true;
            else if (string.Equals(a, "--uninstall", StringComparison.OrdinalIgnoreCase)) uninstall = true;
            else if (string.Equals(a, "--relaunch", StringComparison.OrdinalIgnoreCase)) relaunch = true;
            else if (a.StartsWith("--wait-pid=", StringComparison.OrdinalIgnoreCase)) {
                int.TryParse(a.Substring("--wait-pid=".Length), out waitPid);
            } else if (a.StartsWith("--dir=", StringComparison.OrdinalIgnoreCase)) {
                dirArg = a.Substring("--dir=".Length).Trim('"');
            }
        }

        string targetDir = !string.IsNullOrEmpty(dirArg) ? dirArg : defaultDir;

        if (uninstall) {
            PerformUninstall(targetDir, silent);
            return 0;
        }

        if (silent) {
            string oldDesk = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "Spotube.lnk");
            string oldSm = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "Spotube");
            bool createDesktop = File.Exists(GetDesktopShortcutPath()) || File.Exists(oldDesk);
            bool createStart = Directory.Exists(GetStartMenuDir()) || Directory.Exists(oldSm);
            PerformInstall(targetDir, createDesktop, createStart, waitPid, null);
            if (relaunch) LaunchInstalledApp(targetDir);
            return 0;
        }

        Application.Run(new InstallerForm(targetDir, GetEmbeddedVersion()));
        return 0;
    }
}
