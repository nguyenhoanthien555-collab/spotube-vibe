using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Forms;

static class Program {
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    static extern int SetCurrentProcessExplicitAppUserModelID(string AppID);

    static string FindPythonW(string dir) {
        string bundled = Path.Combine(dir, "runtime", "pythonw.exe");
        if (File.Exists(bundled)) return bundled;

        string venvPyw = Path.Combine(dir, ".venv", "Scripts", "pythonw.exe");
        if (File.Exists(venvPyw)) return venvPyw;

        string localPy313 = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            @"Programs\Python\Python313\pythonw.exe"
        );
        if (File.Exists(localPy313)) return localPy313;

        return "pythonw.exe";
    }

    [STAThread]
    static void Main() {
        try { SetCurrentProcessExplicitAppUserModelID("SpotubeVibe.Desktop.App.1"); } catch {}
        string dir = AppDomain.CurrentDomain.BaseDirectory;
        string pyw = FindPythonW(dir);
        string mainPy = Path.Combine(dir, "main.py");
        bool isBundled = pyw.StartsWith(dir, StringComparison.OrdinalIgnoreCase);

        var psi = new ProcessStartInfo {
            FileName = pyw,
            Arguments = "\"" + mainPy + "\"",
            WorkingDirectory = dir,
            UseShellExecute = false,
            CreateNoWindow = true
        };
        if (isBundled) {
            psi.EnvironmentVariables["PYTHONNOUSERSITE"] = "1";
            psi.EnvironmentVariables.Remove("PYTHONHOME");
            psi.EnvironmentVariables.Remove("PYTHONPATH");
        }
        try {
            Process.Start(psi);
        } catch (Exception ex) {
            MessageBox.Show(
                "Khong the khoi dong Spotube:\n" + ex.Message + "\n\nPath: " + pyw,
                "Spotube",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error
            );
        }
    }
}
