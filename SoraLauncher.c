/* Native Win32 GUI Python Host for Sora.
 * Loads python3xx.dll directly inside Sora.exe so Windows Task Manager displays
 * "Sora" (Sora.exe) with Sora's icon instead of "Python" (pythonw.exe), while
 * keeping 100% compatibility with pywebview/pythonnet and disk-based self-updates.
 */
#define UNICODE
#define _UNICODE
#define WIN32_LEAN_AND_MEAN

#include <windows.h>
#include <shobjidl.h>
#include <stdio.h>
#include <stdlib.h>
#include <wchar.h>

typedef int (*Py_Main_t)(int argc, wchar_t **argv);

static int file_exists(const wchar_t *path) {
    DWORD attr = GetFileAttributesW(path);
    return (attr != INVALID_FILE_ATTRIBUTES && !(attr & FILE_ATTRIBUTE_DIRECTORY));
}

static int find_python_dll_in_dir(const wchar_t *dir, wchar_t *out_dll, size_t out_cap) {
    wchar_t pattern[MAX_PATH];
    WIN32_FIND_DATAW fd;
    /* Prefer exact python313.dll first */
    _snwprintf(out_dll, out_cap, L"%s\\python313.dll", dir);
    if (file_exists(out_dll)) return 1;

    _snwprintf(pattern, MAX_PATH, L"%s\\python3*.dll", dir);
    HANDLE h = FindFirstFileW(pattern, &fd);
    if (h != INVALID_HANDLE_VALUE) {
        do {
            /* Skip python3.dll stub; we need full python3XX.dll */
            if (_wcsicmp(fd.cFileName, L"python3.dll") != 0) {
                _snwprintf(out_dll, out_cap, L"%s\\%s", dir, fd.cFileName);
                FindClose(h);
                return 1;
            }
        } while (FindNextFileW(h, &fd));
        FindClose(h);
    }
    return 0;
}

static int read_venv_home(const wchar_t *cfg_path, wchar_t *out_home, size_t out_cap) {
    FILE *f = _wfopen(cfg_path, L"rb");
    if (!f) return 0;
    char line[1024];
    int found = 0;
    while (fgets(line, sizeof(line), f)) {
        char *p = line;
        while (*p == ' ' || *p == '\t') p++;
        if (_strnicmp(p, "home", 4) == 0) {
            char *eq = strchr(p + 4, '=');
            if (!eq) continue;
            eq++;
            while (*eq == ' ' || *eq == '\t') eq++;
            size_t len = strlen(eq);
            while (len > 0 && (eq[len - 1] == '\r' || eq[len - 1] == '\n' || eq[len - 1] == ' ' || eq[len - 1] == '\t')) {
                eq[--len] = '\0';
            }
            if (len > 0) {
                MultiByteToWideChar(CP_UTF8, 0, eq, -1, out_home, (int)out_cap);
                found = 1;
                break;
            }
        }
    }
    fclose(f);
    return found;
}

int WINAPI wWinMain(HINSTANCE hInstance, HINSTANCE hPrevInstance, LPWSTR lpCmdLine, int nCmdShow) {
    (void)hInstance; (void)hPrevInstance; (void)lpCmdLine; (void)nCmdShow;

    SetCurrentProcessExplicitAppUserModelID(L"Sora.Desktop.App.1");

    wchar_t exe_path[MAX_PATH] = {0};
    GetModuleFileNameW(NULL, exe_path, MAX_PATH);

    wchar_t base_dir[MAX_PATH] = {0};
    wcsncpy(base_dir, exe_path, MAX_PATH - 1);
    wchar_t *slash = wcsrchr(base_dir, L'\\');
    if (slash) *slash = L'\0';

    SetCurrentDirectoryW(base_dir);

    wchar_t main_py[MAX_PATH] = {0};
    _snwprintf(main_py, MAX_PATH, L"%s\\main.py", base_dir);
    if (!file_exists(main_py)) {
        MessageBoxW(NULL, L"Không tìm thấy main.py trong thư mục ứng dụng Sora.", L"Sora", MB_OK | MB_ICONERROR);
        return 1;
    }

    wchar_t py_home[MAX_PATH] = {0};
    wchar_t py_dll[MAX_PATH] = {0};
    int is_bundled = 0;

    /* 1. Bundled portable/installer runtime/ */
    _snwprintf(py_home, MAX_PATH, L"%s\\runtime", base_dir);
    if (find_python_dll_in_dir(py_home, py_dll, MAX_PATH)) {
        is_bundled = 1;
    } else {
        /* 2. Local .venv/pyvenv.cfg -> base Python home */
        wchar_t cfg_path[MAX_PATH] = {0};
        _snwprintf(cfg_path, MAX_PATH, L"%s\\.venv\\pyvenv.cfg", base_dir);
        if (read_venv_home(cfg_path, py_home, MAX_PATH) && find_python_dll_in_dir(py_home, py_dll, MAX_PATH)) {
            is_bundled = 0;
        } else {
            /* 3. Fallback: %LocalAppData%\Programs\Python\Python313 */
            wchar_t local_app[MAX_PATH] = {0};
            if (GetEnvironmentVariableW(L"LOCALAPPDATA", local_app, MAX_PATH) > 0) {
                _snwprintf(py_home, MAX_PATH, L"%s\\Programs\\Python\\Python313", local_app);
                find_python_dll_in_dir(py_home, py_dll, MAX_PATH);
            }
        }
    }

    if (!py_dll[0] || !file_exists(py_dll)) {
        MessageBoxW(NULL, L"Không tìm thấy Python runtime (python313.dll) để khởi động Sora.", L"Sora", MB_OK | MB_ICONERROR);
        return 1;
    }

    SetDllDirectoryW(py_home);
    SetEnvironmentVariableW(L"PYTHONHOME", py_home);
    SetEnvironmentVariableW(L"PYTHONPATH", NULL);
    SetEnvironmentVariableW(L"PYTHONUTF8", L"1");
    if (is_bundled) {
        SetEnvironmentVariableW(L"PYTHONNOUSERSITE", L"1");
    }

    HMODULE hPy = LoadLibraryExW(py_dll, NULL, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (!hPy) {
        wchar_t msg[512];
        _snwprintf(msg, 512, L"Không nạp được Python DLL:\n%s", py_dll);
        MessageBoxW(NULL, msg, L"Sora", MB_OK | MB_ICONERROR);
        return 1;
    }

    Py_Main_t py_main = (Py_Main_t)GetProcAddress(hPy, "Py_Main");
    if (!py_main) {
        MessageBoxW(NULL, L"Không tìm thấy Py_Main trong python313.dll.", L"Sora", MB_OK | MB_ICONERROR);
        FreeLibrary(hPy);
        return 1;
    }

    wchar_t *argv_py[2];
    argv_py[0] = exe_path;
    argv_py[1] = main_py;
    int rc = py_main(2, argv_py);
    return rc;
}
