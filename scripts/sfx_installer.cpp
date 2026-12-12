// Modern Dark Monochrome Win32 GUI Installation Wizard + Self-Extracting Installer for EditorHub.
// Layout of Setup EXE: [stub.exe bytes][payload.zip bytes][uint64_t payload_size][8-byte magic "NLESFX01"]
//
// Interactive mode (double-click):
//   - Auto-detects existing EditorHub installation (Registry + EditorHub.exe) and switches to Upgrade Mode.
//   - Page 1: Welcome & Install/Upgrade Options (Destination folder + Browse..., Desktop / Start Menu shortcuts)
//   - Page 2: Installing / Upgrading (Closes running EditorHub.exe, extracts files, updates shortcuts & registry)
//   - Page 3: Complete ("Launch EditorHub now" + Finish)
//
// Silent / CI automation mode:
//   --silent | /S   or   --install-dir <dir> --no-launch [--no-shortcut]

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <commctrl.h>
#include <objbase.h>
#include <shellapi.h>
#include <shlobj.h>
#include <tlhelp32.h>

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <functional>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace {

constexpr char kMagic[8] = {'N', 'L', 'E', 'S', 'F', 'X', '0', '1'};
constexpr wchar_t kVersionW[] = L"1.0.1";
constexpr wchar_t kWindowClass[] = L"EditorHubModernSetupWnd";
constexpr wchar_t kUninstallRegKey[] =
    L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\EditorHub";

constexpr UINT WM_INSTALL_PROGRESS = WM_APP + 1;
constexpr UINT WM_INSTALL_DONE = WM_APP + 2;

// Monochrome Dark Studio Palette (strictly zero blue)
constexpr COLORREF COL_BG = RGB(20, 20, 23);           // #141417
constexpr COLORREF COL_SURFACE = RGB(25, 25, 28);      // #19191C
constexpr COLORREF COL_INPUT_BG = RGB(30, 30, 34);     // #1E1E22
constexpr COLORREF COL_BTN_SEC = RGB(36, 36, 40);      // #242428
constexpr COLORREF COL_BTN_SEC_HOV = RGB(50, 50, 58);  // #32323A
constexpr COLORREF COL_BTN_PRI = RGB(68, 68, 76);      // #44444C
constexpr COLORREF COL_BTN_PRI_HOV = RGB(86, 86, 96);  // #565660
constexpr COLORREF COL_BTN_PRI_DN = RGB(54, 54, 60);   // #36363C
constexpr COLORREF COL_BORDER = RGB(44, 44, 50);       // #2C2C32
constexpr COLORREF COL_BORDER_PRI = RGB(112, 112, 122);// #70707A
constexpr COLORREF COL_TEXT_PRI = RGB(235, 235, 240);  // #EBEBF0
constexpr COLORREF COL_TEXT_SEC = RGB(150, 150, 160);  // #9696A0
constexpr COLORREF COL_TEXT_MUTED = RGB(110, 110, 118);// #6E6E76
constexpr COLORREF COL_PROG_FILL = RGB(220, 220, 228); // #DCDCE4
constexpr COLORREF COL_CLOSE_HOV = RGB(64, 64, 72);    // #404048

enum ControlId : int {
    IDC_DIR_EDIT = 101,
    IDC_BROWSE_BTN = 102,
    IDC_CHK_DESKTOP = 103,
    IDC_CHK_STARTMENU = 104,
    IDC_CHK_ASSOC_PROJ = 105,
    IDC_STATUS_LABEL = 106,
    IDC_CHK_LAUNCH = 107,
    IDC_BTN_PRIMARY = 108,
    IDC_BTN_CANCEL = 109,
    IDC_BODY_DESC = 110,
    IDC_DIR_LABEL = 111,
    IDC_DONE_PATH = 112,
};

enum class WizardPage {
    Options = 0,
    Installing = 1,
    Complete = 2,
};

struct InstallOptions {
    std::filesystem::path install_dir;
    bool create_desktop_shortcut = true;
    bool create_start_menu = true;
    bool associate_proj = true;
    bool launch_after = true;
    bool silent = false;
    bool is_upgrade = false;
    std::wstring existing_version;
};

bool is_zh_ui() {
    const LANGID lang = GetUserDefaultUILanguage();
    return (lang & 0x3FF) == 0x04;
}

const wchar_t* tr(const wchar_t* zh, const wchar_t* en) {
    return is_zh_ui() ? zh : en;
}

void enable_per_monitor_dpi() {
    HMODULE user32 = GetModuleHandleW(L"user32.dll");
    if (user32) {
        using FnSetDpiCtx = BOOL(WINAPI*)(HANDLE);
        auto fn = reinterpret_cast<FnSetDpiCtx>(
            reinterpret_cast<void*>(GetProcAddress(user32, "SetProcessDpiAwarenessContext")));
        if (fn && fn(reinterpret_cast<HANDLE>(-4))) { // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
            return;
        }
        using FnSetDpiAware = BOOL(WINAPI*)();
        auto fn2 = reinterpret_cast<FnSetDpiAware>(
            reinterpret_cast<void*>(GetProcAddress(user32, "SetProcessDPIAware")));
        if (fn2) {
            fn2();
        }
    }
}

void enable_win11_rounded_corners(HWND hwnd) {
    HMODULE dwm = LoadLibraryW(L"dwmapi.dll");
    if (!dwm) return;
    using FnDwmSetAttr = HRESULT(WINAPI*)(HWND, DWORD, LPCVOID, DWORD);
    auto fn = reinterpret_cast<FnDwmSetAttr>(
        reinterpret_cast<void*>(GetProcAddress(dwm, "DwmSetWindowAttribute")));
    if (fn) {
        DWORD pref = 2; // DWMWCP_ROUND
        fn(hwnd, 33 /* DWMWA_WINDOW_CORNER_PREFERENCE */, &pref, sizeof(pref));
        BOOL dark = TRUE;
        fn(hwnd, 20 /* DWMWA_USE_IMMERSIVE_DARK_MODE */, &dark, sizeof(dark));
    }
    FreeLibrary(dwm);
}

int run_hidden_cmd(const std::wstring& cmd_line) {
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESHOWWINDOW;
    si.wShowWindow = SW_HIDE;

    PROCESS_INFORMATION pi{};
    std::vector<wchar_t> mutable_cmd(cmd_line.begin(), cmd_line.end());
    mutable_cmd.push_back(L'\0');

    if (!CreateProcessW(
            nullptr,
            mutable_cmd.data(),
            nullptr,
            nullptr,
            FALSE,
            CREATE_NO_WINDOW,
            nullptr,
            nullptr,
            &si,
            &pi)) {
        return -1;
    }

    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD exit_code = 1;
    GetExitCodeProcess(pi.hProcess, &exit_code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return static_cast<int>(exit_code);
}

std::wstring get_self_path() {
    std::vector<wchar_t> buf(MAX_PATH * 4, L'\0');
    const DWORD len = GetModuleFileNameW(nullptr, buf.data(), static_cast<DWORD>(buf.size()));
    return std::wstring(buf.data(), len);
}

std::wstring get_env_w(const wchar_t* name) {
    const DWORD need = GetEnvironmentVariableW(name, nullptr, 0);
    if (need == 0) {
        return {};
    }
    std::vector<wchar_t> buf(need, L'\0');
    GetEnvironmentVariableW(name, buf.data(), need);
    return std::wstring(buf.data());
}

std::filesystem::path default_install_dir() {
    const std::wstring local_app = get_env_w(L"LOCALAPPDATA");
    if (!local_app.empty()) {
        return std::filesystem::path(local_app) / L"EditorHub";
    }
    return std::filesystem::temp_directory_path() / L"EditorHub";
}

bool read_reg_string(HKEY root, const wchar_t* subkey, const wchar_t* value_name, std::wstring& out) {
    HKEY hkey = nullptr;
    if (RegOpenKeyExW(root, subkey, 0, KEY_READ, &hkey) != ERROR_SUCCESS) {
        return false;
    }
    DWORD type = 0;
    DWORD bytes = 0;
    LONG rc = RegQueryValueExW(hkey, value_name, nullptr, &type, nullptr, &bytes);
    if (rc == ERROR_SUCCESS && (type == REG_SZ || type == REG_EXPAND_SZ) && bytes >= sizeof(wchar_t)) {
        std::vector<wchar_t> buf(bytes / sizeof(wchar_t) + 1, L'\0');
        rc = RegQueryValueExW(hkey, value_name, nullptr, &type, reinterpret_cast<LPBYTE>(buf.data()), &bytes);
        if (rc == ERROR_SUCCESS) {
            out = buf.data();
            RegCloseKey(hkey);
            return !out.empty();
        }
    }
    RegCloseKey(hkey);
    return false;
}

void detect_existing_installation(InstallOptions& opts, bool allow_override_dir) {
    std::wstring reg_dir;
    std::wstring reg_ver;
    if (read_reg_string(HKEY_CURRENT_USER, kUninstallRegKey, L"InstallLocation", reg_dir)) {
        std::error_code ec;
        if (allow_override_dir && std::filesystem::exists(std::filesystem::path(reg_dir) / L"EditorHub.exe", ec)) {
            opts.install_dir = std::filesystem::path(reg_dir);
        }
    }
    if (read_reg_string(HKEY_CURRENT_USER, kUninstallRegKey, L"DisplayVersion", reg_ver)) {
        opts.existing_version = reg_ver;
    }
    std::error_code ec;
    opts.is_upgrade = std::filesystem::exists(opts.install_dir / L"EditorHub.exe", ec);
}

std::wstring escape_ps_single_quoted(const std::wstring& s) {
    std::wstring out;
    out.reserve(s.size() + 8);
    for (wchar_t ch : s) {
        if (ch == L'\'') {
            out += L"''";
        } else {
            out += ch;
        }
    }
    return out;
}

void launch_installed_app(const std::filesystem::path& install_dir) {
    const std::filesystem::path app_exe = install_dir / L"EditorHub.exe";
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi{};
    std::wstring launch_cmd = L"\"" + app_exe.wstring() + L"\"";
    std::vector<wchar_t> mutable_launch(launch_cmd.begin(), launch_cmd.end());
    mutable_launch.push_back(L'\0');
    if (CreateProcessW(
            nullptr,
            mutable_launch.data(),
            nullptr,
            nullptr,
            FALSE,
            0,
            nullptr,
            install_dir.wstring().c_str(),
            &si,
            &pi)) {
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
}

std::wstring build_post_install_ps_script(
    const InstallOptions& opts,
    const std::filesystem::path& app_exe,
    const std::filesystem::path& uninstall_cmd,
    bool upgrading) {
    const std::wstring app_ps = escape_ps_single_quoted(app_exe.wstring());
    const std::wstring dir_ps = escape_ps_single_quoted(opts.install_dir.wstring());
    const std::wstring un_ps = escape_ps_single_quoted(uninstall_cmd.wstring());

    std::wstring ps_body = L"$ws = New-Object -ComObject WScript.Shell; ";
    if (opts.create_desktop_shortcut) {
        ps_body +=
            L"$desk = [Environment]::GetFolderPath('Desktop'); "
            L"$lnk = $ws.CreateShortcut($desk + '\\EditorHub.lnk'); "
            L"$lnk.TargetPath = '" + app_ps + L"'; "
            L"$lnk.WorkingDirectory = '" + dir_ps + L"'; "
            L"$lnk.Save(); ";
    }
    if (opts.create_start_menu) {
        ps_body +=
            L"$smDir = Join-Path ([Environment]::GetFolderPath('Programs')) 'EditorHub'; "
            L"New-Item -ItemType Directory -Force -Path $smDir | Out-Null; "
            L"$smLnk = $ws.CreateShortcut((Join-Path $smDir 'EditorHub.lnk')); "
            L"$smLnk.TargetPath = '" + app_ps + L"'; "
            L"$smLnk.WorkingDirectory = '" + dir_ps + L"'; "
            L"$smLnk.Save(); "
            L"$unLnk = $ws.CreateShortcut((Join-Path $smDir 'Uninstall EditorHub.lnk')); "
            L"$unLnk.TargetPath = '" + un_ps + L"'; "
            L"$unLnk.WorkingDirectory = '" + dir_ps + L"'; "
            L"$unLnk.Save(); ";
    }
    if (opts.associate_proj) {
        ps_body +=
            L"$extKey = 'HKCU:\\Software\\Classes\\.proj'; "
            L"New-Item -Path $extKey -Force | Out-Null; "
            L"Set-ItemProperty -Path $extKey -Name '(default)' -Value 'EditorHub.Project'; "
            L"$progKey = 'HKCU:\\Software\\Classes\\EditorHub.Project'; "
            L"New-Item -Path ($progKey + '\\DefaultIcon') -Force | Out-Null; "
            L"Set-ItemProperty -Path ($progKey + '\\DefaultIcon') -Name '(default)' -Value '" + app_ps + L",0'; "
            L"New-Item -Path ($progKey + '\\shell\\open\\command') -Force | Out-Null; "
            L"Set-ItemProperty -Path ($progKey + '\\shell\\open\\command') -Name '(default)' -Value ('\"' + '" + app_ps + L"' + '\" \"%1\"'); ";
    }
    if (opts.create_start_menu || upgrading) {
        ps_body +=
            L"$reg = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\EditorHub'; "
            L"New-Item -Path $reg -Force | Out-Null; "
            L"Set-ItemProperty -Path $reg -Name 'DisplayName' -Value 'EditorHub'; "
            L"Set-ItemProperty -Path $reg -Name 'DisplayVersion' -Value '" + std::wstring(kVersionW) + L"'; "
            L"Set-ItemProperty -Path $reg -Name 'Publisher' -Value 'EditorHub'; "
            L"Set-ItemProperty -Path $reg -Name 'InstallLocation' -Value '" + dir_ps + L"'; "
            L"Set-ItemProperty -Path $reg -Name 'DisplayIcon' -Value '" + app_ps + L"'; "
            L"Set-ItemProperty -Path $reg -Name 'UninstallString' -Value 'cmd.exe /c \\\"" + un_ps + L"\\\"'; "
            L"Set-ItemProperty -Path $reg -Name 'NoModify' -Type DWord -Value 1; "
            L"Set-ItemProperty -Path $reg -Name 'NoRepair' -Type DWord -Value 1;";
    }
    return ps_body;
}

using ProgressCallback = std::function<void(int pct, const std::wstring& status)>;

int perform_install(
    const InstallOptions& opts,
    const ProgressCallback& report,
    std::wstring& error_out) {
    auto emit = [&](int pct, const std::wstring& msg) {
        if (report) {
            report(pct, msg);
        }
    };

    emit(5, tr(L"正在校验安装包...", L"Verifying installer package..."));
    const std::filesystem::path self_path = get_self_path();
    std::ifstream in(self_path, std::ios::binary | std::ios::ate);
    if (!in.is_open()) {
        error_out = tr(L"无法打开安装程序。", L"Unable to open installer executable.");
        return 2;
    }

    const std::streamoff total_size = in.tellg();
    if (total_size < 16) {
        error_out = tr(L"安装包数据无效（文件过小）。", L"Invalid installer payload (file too small).");
        return 3;
    }

    in.seekg(total_size - 16, std::ios::beg);
    uint64_t payload_size = 0;
    char magic[8]{};
    in.read(reinterpret_cast<char*>(&payload_size), sizeof(payload_size));
    in.read(magic, sizeof(magic));
    if (std::memcmp(magic, kMagic, 8) != 0 ||
        payload_size == 0 ||
        static_cast<uint64_t>(total_size - 16) < payload_size) {
        error_out = tr(L"安装包已损坏或格式无效。", L"Invalid or corrupted EditorHub installer payload.");
        return 4;
    }

    std::error_code ec;
    const bool upgrading = std::filesystem::exists(opts.install_dir / L"EditorHub.exe", ec);
    if (upgrading) {
        emit(8, tr(L"正在关闭运行中的 EditorHub...", L"Closing running EditorHub instances..."));
        run_hidden_cmd(L"taskkill /F /IM EditorHub.exe");
        Sleep(350);
    }

    std::filesystem::create_directories(opts.install_dir, ec);
    if (ec) {
        error_out = std::wstring(tr(L"无法创建安装目录:\n", L"Cannot create installation folder:\n")) +
                    opts.install_dir.wstring();
        return 5;
    }

    emit(12, tr(L"正在准备安装数据...", L"Preparing archive payload..."));
    const std::filesystem::path temp_zip =
        std::filesystem::temp_directory_path() / L"EditorHub_payload.zip";
    {
        std::ofstream out(temp_zip, std::ios::binary | std::ios::trunc);
        if (!out.is_open()) {
            error_out = tr(L"无法写入临时解压文件。", L"Cannot write temporary extraction archive.");
            return 6;
        }
        in.seekg(total_size - 16 - static_cast<std::streamoff>(payload_size), std::ios::beg);
        std::vector<char> chunk(1024 * 1024);
        uint64_t remaining = payload_size;
        uint64_t copied = 0;
        while (remaining > 0) {
            const size_t to_read = static_cast<size_t>(std::min<uint64_t>(chunk.size(), remaining));
            in.read(chunk.data(), static_cast<std::streamsize>(to_read));
            const std::streamsize got = in.gcount();
            if (got <= 0) {
                error_out = tr(L"读取安装包数据时发生意外中断。", L"Unexpected end of file while reading payload.");
                return 7;
            }
            out.write(chunk.data(), got);
            remaining -= static_cast<uint64_t>(got);
            copied += static_cast<uint64_t>(got);
            const int pct = 12 + static_cast<int>((copied * 36) / payload_size);
            emit(pct, tr(L"正在读取内置组件包...", L"Reading embedded package..."));
        }
    }

    emit(52, upgrading
        ? tr(L"正在覆盖升级 EditorHub 与 FFmpeg 运行库...", L"Upgrading EditorHub files and FFmpeg runtime...")
        : tr(L"正在解压 EditorHub 与 FFmpeg 运行库...", L"Extracting EditorHub files and FFmpeg runtime..."));
    const std::wstring extract_cmd =
        L"tar.exe -xf \"" + temp_zip.wstring() + L"\" -C \"" + opts.install_dir.wstring() + L"\"";
    const int tar_rc = run_hidden_cmd(extract_cmd);
    std::filesystem::remove(temp_zip, ec);
    if (tar_rc != 0) {
        error_out = std::wstring(tr(L"解压文件失败:\n", L"Failed to extract EditorHub files to:\n")) +
                    opts.install_dir.wstring();
        return 8;
    }

    emit(84, tr(L"正在更新卸载程序与系统注册信息...", L"Updating uninstaller and registry..."));
    const std::filesystem::path app_exe = opts.install_dir / L"EditorHub.exe";
    const std::filesystem::path uninstall_cmd = opts.install_dir / L"Uninstall.cmd";
    {
        std::ofstream uout(uninstall_cmd, std::ios::binary | std::ios::trunc);
        if (uout.is_open()) {
            uout << "@echo off\r\n"
                 << "setlocal\r\n"
                 << "echo Uninstalling EditorHub...\r\n"
                 << "taskkill /F /IM EditorHub.exe >nul 2>&1\r\n"
                 << "del /F /Q \"%USERPROFILE%\\Desktop\\EditorHub.lnk\" >nul 2>&1\r\n"
                 << "rmdir /S /Q \"%APPDATA%\\Microsoft\\Windows\\Start Menu\\Programs\\EditorHub\" >nul 2>&1\r\n"
                 << "reg delete \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\EditorHub\" /f >nul 2>&1\r\n"
                 << "set \"INST_DIR=%~dp0\"\r\n"
                 << "if \"%INST_DIR:~-1%\"==\"\\\" set \"INST_DIR=%INST_DIR:~0,-1%\"\r\n"
                 << "start \"\" /min cmd /c \"ping 127.0.0.1 -n 2 >nul & rmdir /S /Q \\\"%INST_DIR%\\\"\"\r\n"
                 << "exit /b 0\r\n";
        }
    }

    if (opts.create_desktop_shortcut || opts.create_start_menu || opts.associate_proj || upgrading) {
        emit(92, tr(L"正在创建快捷方式...", L"Creating shortcuts & registering application..."));
        const std::wstring ps_body =
            build_post_install_ps_script(opts, app_exe, uninstall_cmd, upgrading);
        const std::wstring ps_cmd =
            L"powershell.exe -NoProfile -ExecutionPolicy Bypass -Command \"" + ps_body + L"\"";
        run_hidden_cmd(ps_cmd);
    }

    emit(100, upgrading ? tr(L"升级完成！", L"Upgrade complete!") : tr(L"安装完成！", L"Installation complete!"));
    return 0;
}

struct WizardState {
    InstallOptions opts;
    WizardPage page = WizardPage::Options;
    UINT dpi = 96;

    HFONT font_normal = nullptr;
    HFONT font_bold = nullptr;
    HFONT font_title = nullptr;
    HFONT font_small = nullptr;
    HBRUSH br_bg = nullptr;
    HBRUSH br_surface = nullptr;
    HBRUSH br_input = nullptr;

    HWND h_body_desc = nullptr;
    HWND h_dir_label = nullptr;
    HWND h_dir_edit = nullptr;
    HWND h_browse_btn = nullptr;
    HWND h_chk_desktop = nullptr;
    HWND h_chk_startmenu = nullptr;
    HWND h_chk_assoc_proj = nullptr;
    HWND h_status_label = nullptr;
    HWND h_done_path = nullptr;
    HWND h_chk_launch = nullptr;
    HWND h_btn_primary = nullptr;
    HWND h_btn_cancel = nullptr;

    int progress_pct = 0;
    bool hover_min = false;
    bool hover_close = false;

    std::mutex mu;
    std::wstring pending_status;
    std::wstring error_message;
    std::thread worker;
    bool install_succeeded = false;

    int sx(int px) const { return MulDiv(px, static_cast<int>(dpi), 96); }
};

void set_ctrl_visible(HWND h, bool show) {
    if (h) {
        ShowWindow(h, show ? SW_SHOW : SW_HIDE);
    }
}

void update_mode_copy(WizardState* st) {
    if (st->opts.is_upgrade) {
        std::wstring desc = tr(
            L"检测到本机已安装 EditorHub",
            L"Existing EditorHub installation detected");
        if (!st->opts.existing_version.empty()) {
            desc += L" (v" + st->opts.existing_version + L")";
        }
        desc += tr(
            L"。\r\n点击“立即升级”将原地更新至 v1.0.1，保留现有工程、设置与密钥。",
            L".\r\nClick Upgrade Now to update in place to v1.0.1 while preserving projects and settings.");
        SetWindowTextW(st->h_body_desc, desc.c_str());
        if (st->page == WizardPage::Options) {
            SetWindowTextW(st->h_btn_primary, tr(L"立即升级", L"Upgrade Now"));
        }
    } else {
        SetWindowTextW(
            st->h_body_desc,
            tr(L"将 EditorHub（视频剪辑、音频与 MIDI、图像工作室、批量转码）安装到您的电脑。\r\n选择安装目录后点击“立即安装”。",
               L"Install EditorHub (Video, Audio & MIDI, Picture Studio, Batch Encoder) on your computer.\r\nChoose the destination folder and click Install Now."));
        if (st->page == WizardPage::Options) {
            SetWindowTextW(st->h_btn_primary, tr(L"立即安装", L"Install Now"));
        }
    }
}

void apply_wizard_page(HWND hwnd, WizardState* st, WizardPage next_page) {
    st->page = next_page;
    const bool is_opts = (next_page == WizardPage::Options);
    const bool is_inst = (next_page == WizardPage::Installing);
    const bool is_done = (next_page == WizardPage::Complete);

    set_ctrl_visible(st->h_body_desc, is_opts);
    set_ctrl_visible(st->h_dir_label, is_opts);
    set_ctrl_visible(st->h_dir_edit, is_opts);
    set_ctrl_visible(st->h_browse_btn, is_opts);
    set_ctrl_visible(st->h_chk_desktop, is_opts);
    set_ctrl_visible(st->h_chk_startmenu, is_opts);
    set_ctrl_visible(st->h_chk_assoc_proj, is_opts);

    set_ctrl_visible(st->h_status_label, is_inst);

    set_ctrl_visible(st->h_done_path, is_done);
    set_ctrl_visible(st->h_chk_launch, is_done && st->install_succeeded);

    if (is_opts) {
        update_mode_copy(st);
        EnableWindow(st->h_btn_primary, TRUE);
        EnableWindow(st->h_btn_cancel, TRUE);
        SetWindowTextW(st->h_btn_cancel, tr(L"取消", L"Cancel"));
    } else if (is_inst) {
        SetWindowTextW(
            st->h_btn_primary,
            st->opts.is_upgrade ? tr(L"正在升级...", L"Upgrading...") : tr(L"正在安装...", L"Installing..."));
        EnableWindow(st->h_btn_primary, FALSE);
        EnableWindow(st->h_btn_cancel, FALSE);
    } else if (is_done) {
        SetWindowTextW(st->h_btn_primary, tr(L"完成", L"Finish"));
        EnableWindow(st->h_btn_primary, TRUE);
        EnableWindow(st->h_btn_cancel, FALSE);
        ShowWindow(st->h_btn_cancel, SW_HIDE);

        if (st->install_succeeded) {
            const std::wstring summary =
                std::wstring(st->opts.is_upgrade
                    ? tr(L"EditorHub 已成功升级至 v", L"EditorHub has been upgraded to v")
                    : tr(L"EditorHub v", L"EditorHub v")) +
                std::wstring(kVersionW) +
                std::wstring(st->opts.is_upgrade
                    ? tr(L"。\r\n\r\n安装目录：\r\n", L".\r\n\r\nInstallation folder:\r\n")
                    : tr(L" 已成功安装。\r\n\r\n安装目录：\r\n", L" has been installed.\r\n\r\nInstallation folder:\r\n")) +
                st->opts.install_dir.wstring();
            SetWindowTextW(st->h_done_path, summary.c_str());
        } else {
            std::wstring err;
            {
                std::lock_guard<std::mutex> lock(st->mu);
                err = st->error_message;
            }
            const std::wstring summary =
                std::wstring(tr(L"安装失败：\r\n\r\n", L"Installation failed:\r\n\r\n")) + err;
            SetWindowTextW(st->h_done_path, summary.c_str());
        }
    }

    InvalidateRect(hwnd, nullptr, TRUE);
}

void browse_for_install_folder(HWND hwnd, WizardState* st) {
    BROWSEINFOW bi{};
    bi.hwndOwner = hwnd;
    bi.lpszTitle = tr(L"选择 EditorHub 安装目录：", L"Select installation folder for EditorHub:");
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_USENEWUI;

    PIDLIST_ABSOLUTE pidl = SHBrowseForFolderW(&bi);
    if (!pidl) {
        return;
    }
    wchar_t chosen[MAX_PATH * 2]{};
    if (SHGetPathFromIDListW(pidl, chosen)) {
        std::filesystem::path p(chosen);
        const std::wstring leaf = p.filename().wstring();
        if (_wcsicmp(leaf.c_str(), L"EditorHub") != 0) {
            p /= L"EditorHub";
        }
        SetWindowTextW(st->h_dir_edit, p.wstring().c_str());
        st->opts.install_dir = p;
        detect_existing_installation(st->opts, false);
        update_mode_copy(st);
        InvalidateRect(hwnd, nullptr, TRUE);
    }
    CoTaskMemFree(pidl);
}

std::vector<DWORD> find_running_editorhub_pids() {
    std::vector<DWORD> pids;
    const DWORD self_pid = GetCurrentProcessId();
    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snap == INVALID_HANDLE_VALUE) {
        return pids;
    }
    PROCESSENTRY32W pe{};
    pe.dwSize = sizeof(pe);
    if (Process32FirstW(snap, &pe)) {
        do {
            if (pe.th32ProcessID != self_pid && _wcsicmp(pe.szExeFile, L"EditorHub.exe") == 0) {
                pids.push_back(pe.th32ProcessID);
            }
        } while (Process32NextW(snap, &pe));
    }
    CloseHandle(snap);
    return pids;
}

bool close_running_editorhub_processes(const std::vector<DWORD>& pids) {
    struct EnumCtx {
        const std::vector<DWORD>* pids;
    } ctx{&pids};
    EnumWindows(
        [](HWND hwnd, LPARAM lp) -> BOOL {
            auto* c = reinterpret_cast<EnumCtx*>(lp);
            DWORD pid = 0;
            GetWindowThreadProcessId(hwnd, &pid);
            if (std::find(c->pids->begin(), c->pids->end(), pid) != c->pids->end()) {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            return TRUE;
        },
        reinterpret_cast<LPARAM>(&ctx));

    for (int i = 0; i < 15; ++i) {
        if (find_running_editorhub_pids().empty()) {
            return true;
        }
        Sleep(100);
    }

    for (DWORD pid : find_running_editorhub_pids()) {
        HANDLE h = OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, FALSE, pid);
        if (h) {
            TerminateProcess(h, 0);
            WaitForSingleObject(h, 2000);
            CloseHandle(h);
        }
    }
    return find_running_editorhub_pids().empty();
}

void start_install_worker(HWND hwnd, WizardState* st) {
    wchar_t dir_buf[MAX_PATH * 4]{};
    GetWindowTextW(st->h_dir_edit, dir_buf, static_cast<int>(std::size(dir_buf)));
    std::wstring dir_str(dir_buf);
    while (!dir_str.empty() && (dir_str.back() == L' ' || dir_str.back() == L'\t')) {
        dir_str.pop_back();
    }
    if (dir_str.empty()) {
        MessageBoxW(
            hwnd,
            tr(L"请输入有效的安装目录。", L"Please enter a valid installation folder."),
            L"EditorHub Setup",
            MB_ICONWARNING);
        return;
    }

    st->opts.install_dir = std::filesystem::path(dir_str);
    detect_existing_installation(st->opts, false);

    st->progress_pct = 0;
    SetWindowTextW(st->h_status_label, tr(L"正在准备...", L"Starting..."));
    apply_wizard_page(hwnd, st, WizardPage::Installing);

    const InstallOptions opts_copy = st->opts;
    st->worker = std::thread([hwnd, st, opts_copy]() {
        std::wstring err;
        const int rc = perform_install(
            opts_copy,
            [hwnd, st](int pct, const std::wstring& msg) {
                {
                    std::lock_guard<std::mutex> lock(st->mu);
                    st->pending_status = msg;
                }
                PostMessageW(hwnd, WM_INSTALL_PROGRESS, static_cast<WPARAM>(pct), 0);
            },
            err);
        if (rc != 0) {
            std::lock_guard<std::mutex> lock(st->mu);
            st->error_message = err.empty() ? tr(L"未知错误。", L"Unknown installation error.") : err;
        }
        PostMessageW(hwnd, WM_INSTALL_DONE, static_cast<WPARAM>(rc), 0);
    });
}

void draw_round_rect(HDC hdc, RECT rc, int radius, COLORREF fill, COLORREF border) {
    HBRUSH br = CreateSolidBrush(fill);
    HPEN pen = CreatePen(PS_SOLID, 1, border);
    HGDIOBJ old_br = SelectObject(hdc, br);
    HGDIOBJ old_pen = SelectObject(hdc, pen);
    RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
    SelectObject(hdc, old_br);
    SelectObject(hdc, old_pen);
    DeleteObject(br);
    DeleteObject(pen);
}

void draw_owner_button(const DRAWITEMSTRUCT* dis, WizardState* st, bool is_primary) {
    HDC hdc = dis->hDC;
    RECT rc = dis->rcItem;
    const bool disabled = (dis->itemState & ODS_DISABLED) != 0;
    const bool pressed = (dis->itemState & ODS_SELECTED) != 0;

    POINT pt{};
    GetCursorPos(&pt);
    ScreenToClient(dis->hwndItem, &pt);
    RECT client_rc{};
    GetClientRect(dis->hwndItem, &client_rc);
    const bool hovered = !disabled && PtInRect(&client_rc, pt);

    COLORREF fill = is_primary ? COL_BTN_PRI : COL_BTN_SEC;
    COLORREF border = is_primary ? COL_BORDER_PRI : COL_BORDER;
    COLORREF fg = COL_TEXT_PRI;
    if (disabled) {
        fill = COL_SURFACE;
        border = COL_BORDER;
        fg = COL_TEXT_MUTED;
    } else if (pressed) {
        fill = is_primary ? COL_BTN_PRI_DN : COL_INPUT_BG;
    } else if (hovered) {
        fill = is_primary ? COL_BTN_PRI_HOV : COL_BTN_SEC_HOV;
    }

    HBRUSH bg_br = CreateSolidBrush(is_primary || dis->CtlID == IDC_BTN_CANCEL ? COL_SURFACE : COL_BG);
    FillRect(hdc, &rc, bg_br);
    DeleteObject(bg_br);

    draw_round_rect(hdc, rc, st->sx(8), fill, border);

    wchar_t text[128]{};
    GetWindowTextW(dis->hwndItem, text, static_cast<int>(std::size(text)));
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, fg);
    HGDIOBJ old_f = SelectObject(hdc, st->font_normal);
    DrawTextW(hdc, text, -1, &rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    SelectObject(hdc, old_f);
}

bool checkbox_state_for_id(const WizardState* st, int ctl_id) {
    if (!st) return false;
    switch (ctl_id) {
        case IDC_CHK_DESKTOP: return st->opts.create_desktop_shortcut;
        case IDC_CHK_STARTMENU: return st->opts.create_start_menu;
        case IDC_CHK_ASSOC_PROJ: return st->opts.associate_proj;
        case IDC_CHK_LAUNCH: return st->opts.launch_after;
        default: return false;
    }
}

bool toggle_checkbox_for_id(WizardState* st, int ctl_id) {
    if (!st) return false;
    switch (ctl_id) {
        case IDC_CHK_DESKTOP:
            st->opts.create_desktop_shortcut = !st->opts.create_desktop_shortcut;
            return true;
        case IDC_CHK_STARTMENU:
            st->opts.create_start_menu = !st->opts.create_start_menu;
            return true;
        case IDC_CHK_ASSOC_PROJ:
            st->opts.associate_proj = !st->opts.associate_proj;
            return true;
        case IDC_CHK_LAUNCH:
            st->opts.launch_after = !st->opts.launch_after;
            return true;
        default:
            return false;
    }
}

void draw_owner_checkbox(const DRAWITEMSTRUCT* dis, WizardState* st) {
    HDC hdc = dis->hDC;
    RECT rc = dis->rcItem;
    const bool checked = checkbox_state_for_id(st, static_cast<int>(dis->CtlID));

    POINT pt{};
    GetCursorPos(&pt);
    ScreenToClient(dis->hwndItem, &pt);
    RECT client_rc{};
    GetClientRect(dis->hwndItem, &client_rc);
    const bool hovered = PtInRect(&client_rc, pt) != 0;

    HBRUSH bg_br = CreateSolidBrush(COL_BG);
    FillRect(hdc, &rc, bg_br);
    DeleteObject(bg_br);

    const int box_sz = st->sx(16);
    const int box_y = (rc.bottom - rc.top - box_sz) / 2;
    RECT box{rc.left, box_y, rc.left + box_sz, box_y + box_sz};
    const COLORREF box_fill = checked
        ? (hovered ? COL_BTN_PRI_HOV : COL_BTN_PRI)
        : (hovered ? COL_BTN_SEC_HOV : COL_INPUT_BG);
    const COLORREF box_border = (checked || hovered) ? COL_BORDER_PRI : COL_BORDER;
    draw_round_rect(hdc, box, st->sx(4), box_fill, box_border);

    if (checked) {
        HPEN chk_pen = CreatePen(PS_SOLID, std::max(2, st->sx(2)), COL_TEXT_PRI);
        HGDIOBJ old_p = SelectObject(hdc, chk_pen);
        MoveToEx(hdc, box.left + st->sx(3), box.top + st->sx(8), nullptr);
        LineTo(hdc, box.left + st->sx(7), box.top + st->sx(12));
        LineTo(hdc, box.left + st->sx(13), box.top + st->sx(4));
        SelectObject(hdc, old_p);
        DeleteObject(chk_pen);
    }

    wchar_t text[256]{};
    GetWindowTextW(dis->hwndItem, text, static_cast<int>(std::size(text)));
    RECT text_rc{box.right + st->sx(8), rc.top, rc.right, rc.bottom};
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, COL_TEXT_PRI);
    HGDIOBJ old_f = SelectObject(hdc, st->font_normal);
    DrawTextW(hdc, text, -1, &text_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
    SelectObject(hdc, old_f);
}

RECT title_min_rect(const WizardState* st, int w) {
    const int btn_w = st->sx(38);
    const int btn_h = st->sx(36);
    return RECT{w - btn_w * 2, 0, w - btn_w, btn_h};
}

RECT title_close_rect(const WizardState* st, int w) {
    const int btn_w = st->sx(38);
    const int btn_h = st->sx(36);
    return RECT{w - btn_w, 0, w, btn_h};
}

LRESULT CALLBACK wizard_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    auto* st = reinterpret_cast<WizardState*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));

    switch (msg) {
        case WM_CREATE: {
            auto* cs = reinterpret_cast<CREATESTRUCTW*>(lp);
            st = reinterpret_cast<WizardState*>(cs->lpCreateParams);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(st));

            st->br_bg = CreateSolidBrush(COL_BG);
            st->br_surface = CreateSolidBrush(COL_SURFACE);
            st->br_input = CreateSolidBrush(COL_INPUT_BG);

            const wchar_t* ui_font = is_zh_ui() ? L"Microsoft YaHei UI" : L"Segoe UI";
            st->font_normal = CreateFontW(
                -st->sx(13), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                DEFAULT_PITCH | FF_DONTCARE, ui_font);
            st->font_bold = CreateFontW(
                -st->sx(13), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                DEFAULT_PITCH | FF_DONTCARE, ui_font);
            st->font_title = CreateFontW(
                -st->sx(18), 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                DEFAULT_PITCH | FF_DONTCARE, ui_font);
            st->font_small = CreateFontW(
                -st->sx(11), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                DEFAULT_PITCH | FF_DONTCARE, ui_font);

            auto set_font = [&](HWND h, HFONT f) {
                SendMessageW(h, WM_SETFONT, reinterpret_cast<WPARAM>(f), TRUE);
            };

            const int pad_x = st->sx(28);
            const int body_w = st->sx(504);

            // Page 1: Options
            st->h_body_desc = CreateWindowExW(
                0, L"STATIC", L"",
                WS_CHILD | WS_VISIBLE,
                pad_x, st->sx(116), body_w, st->sx(44),
                hwnd, reinterpret_cast<HMENU>(IDC_BODY_DESC), cs->hInstance, nullptr);
            set_font(st->h_body_desc, st->font_normal);

            st->h_dir_label = CreateWindowExW(
                0, L"STATIC", tr(L"安装目录", L"Destination Folder"),
                WS_CHILD | WS_VISIBLE,
                pad_x, st->sx(172), st->sx(200), st->sx(20),
                hwnd, reinterpret_cast<HMENU>(IDC_DIR_LABEL), cs->hInstance, nullptr);
            set_font(st->h_dir_label, st->font_bold);

            st->h_dir_edit = CreateWindowExW(
                0, L"EDIT", st->opts.install_dir.wstring().c_str(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL,
                pad_x + st->sx(8), st->sx(200), st->sx(394), st->sx(22),
                hwnd, reinterpret_cast<HMENU>(IDC_DIR_EDIT), cs->hInstance, nullptr);
            set_font(st->h_dir_edit, st->font_normal);

            st->h_browse_btn = CreateWindowExW(
                0, L"BUTTON", tr(L"浏览...", L"Browse..."),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                pad_x + st->sx(418), st->sx(196), st->sx(86), st->sx(30),
                hwnd, reinterpret_cast<HMENU>(IDC_BROWSE_BTN), cs->hInstance, nullptr);
            set_font(st->h_browse_btn, st->font_normal);

            st->h_chk_desktop = CreateWindowExW(
                0, L"BUTTON", tr(L"创建桌面快捷方式", L"Create Desktop shortcut"),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                pad_x, st->sx(238), st->sx(360), st->sx(24),
                hwnd, reinterpret_cast<HMENU>(IDC_CHK_DESKTOP), cs->hInstance, nullptr);
            set_font(st->h_chk_desktop, st->font_normal);

            st->h_chk_startmenu = CreateWindowExW(
                0, L"BUTTON", tr(L"创建开始菜单快捷方式与卸载入口", L"Create Start Menu shortcuts && Uninstall entry"),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                pad_x, st->sx(266), st->sx(440), st->sx(24),
                hwnd, reinterpret_cast<HMENU>(IDC_CHK_STARTMENU), cs->hInstance, nullptr);
            set_font(st->h_chk_startmenu, st->font_normal);

            st->h_chk_assoc_proj = CreateWindowExW(
                0, L"BUTTON", tr(L"关联 .proj 工程文件", L"Associate .proj project files"),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                pad_x, st->sx(294), st->sx(360), st->sx(24),
                hwnd, reinterpret_cast<HMENU>(IDC_CHK_ASSOC_PROJ), cs->hInstance, nullptr);
            set_font(st->h_chk_assoc_proj, st->font_normal);

            // Page 2: Installing
            st->h_status_label = CreateWindowExW(
                0, L"STATIC", tr(L"正在准备...", L"Preparing..."),
                WS_CHILD,
                pad_x, st->sx(168), st->sx(420), st->sx(22),
                hwnd, reinterpret_cast<HMENU>(IDC_STATUS_LABEL), cs->hInstance, nullptr);
            set_font(st->h_status_label, st->font_normal);

            // Page 3: Complete
            st->h_done_path = CreateWindowExW(
                0, L"STATIC", L"",
                WS_CHILD,
                pad_x, st->sx(124), body_w, st->sx(108),
                hwnd, reinterpret_cast<HMENU>(IDC_DONE_PATH), cs->hInstance, nullptr);
            set_font(st->h_done_path, st->font_normal);

            st->h_chk_launch = CreateWindowExW(
                0, L"BUTTON", tr(L"立即启动 EditorHub", L"Launch EditorHub now"),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW,
                pad_x, st->sx(252), st->sx(300), st->sx(24),
                hwnd, reinterpret_cast<HMENU>(IDC_CHK_LAUNCH), cs->hInstance, nullptr);
            set_font(st->h_chk_launch, st->font_normal);

            // Footer buttons
            st->h_btn_primary = CreateWindowExW(
                0, L"BUTTON", tr(L"立即安装", L"Install Now"),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                st->sx(336), st->sx(348), st->sx(104), st->sx(32),
                hwnd, reinterpret_cast<HMENU>(IDC_BTN_PRIMARY), cs->hInstance, nullptr);
            set_font(st->h_btn_primary, st->font_normal);

            st->h_btn_cancel = CreateWindowExW(
                0, L"BUTTON", tr(L"取消", L"Cancel"),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                st->sx(450), st->sx(348), st->sx(82), st->sx(32),
                hwnd, reinterpret_cast<HMENU>(IDC_BTN_CANCEL), cs->hInstance, nullptr);
            set_font(st->h_btn_cancel, st->font_normal);

            apply_wizard_page(hwnd, st, WizardPage::Options);
            return 0;
        }

        case WM_CTLCOLORSTATIC: {
            HDC hdc = reinterpret_cast<HDC>(wp);
            SetBkColor(hdc, COL_BG);
            SetTextColor(hdc, COL_TEXT_SEC);
            if (st && reinterpret_cast<HWND>(lp) == st->h_dir_label) {
                SetTextColor(hdc, COL_TEXT_PRI);
            } else if (st && reinterpret_cast<HWND>(lp) == st->h_done_path) {
                SetTextColor(hdc, COL_TEXT_PRI);
            }
            return reinterpret_cast<LRESULT>(st ? st->br_bg : GetStockObject(BLACK_BRUSH));
        }

        case WM_CTLCOLOREDIT: {
            HDC hdc = reinterpret_cast<HDC>(wp);
            SetBkColor(hdc, COL_INPUT_BG);
            SetTextColor(hdc, COL_TEXT_PRI);
            return reinterpret_cast<LRESULT>(st ? st->br_input : GetStockObject(BLACK_BRUSH));
        }

        case WM_DRAWITEM: {
            if (!st) break;
            const auto* dis = reinterpret_cast<const DRAWITEMSTRUCT*>(lp);
            if (dis->CtlID == IDC_BTN_PRIMARY) {
                draw_owner_button(dis, st, true);
                return TRUE;
            }
            if (dis->CtlID == IDC_BTN_CANCEL || dis->CtlID == IDC_BROWSE_BTN) {
                draw_owner_button(dis, st, false);
                return TRUE;
            }
            if (dis->CtlID == IDC_CHK_DESKTOP || dis->CtlID == IDC_CHK_STARTMENU ||
                dis->CtlID == IDC_CHK_ASSOC_PROJ || dis->CtlID == IDC_CHK_LAUNCH) {
                draw_owner_checkbox(dis, st);
                return TRUE;
            }
            break;
        }

        case WM_NCHITTEST: {
            if (!st) break;
            POINT pt{static_cast<short>(LOWORD(lp)), static_cast<short>(HIWORD(lp))};
            ScreenToClient(hwnd, &pt);
            RECT rc{};
            GetClientRect(hwnd, &rc);
            const RECT r_min = title_min_rect(st, rc.right);
            const RECT r_cls = title_close_rect(st, rc.right);
            if (pt.y < st->sx(44) && !PtInRect(&r_min, pt) && !PtInRect(&r_cls, pt)) {
                return HTCAPTION;
            }
            return HTCLIENT;
        }

        case WM_MOUSEMOVE: {
            if (!st) break;
            POINT pt{static_cast<short>(LOWORD(lp)), static_cast<short>(HIWORD(lp))};
            RECT rc{};
            GetClientRect(hwnd, &rc);
            const RECT r_min = title_min_rect(st, rc.right);
            const RECT r_cls = title_close_rect(st, rc.right);
            const bool hm = PtInRect(&r_min, pt) != 0;
            const bool hc = PtInRect(&r_cls, pt) != 0;
            if (hm != st->hover_min || hc != st->hover_close) {
                st->hover_min = hm;
                st->hover_close = hc;
                InvalidateRect(hwnd, nullptr, FALSE);
            }
            break;
        }

        case WM_LBUTTONUP: {
            if (!st) break;
            POINT pt{static_cast<short>(LOWORD(lp)), static_cast<short>(HIWORD(lp))};
            RECT rc{};
            GetClientRect(hwnd, &rc);
            const RECT r_min = title_min_rect(st, rc.right);
            const RECT r_cls = title_close_rect(st, rc.right);
            if (PtInRect(&r_min, pt)) {
                ShowWindow(hwnd, SW_MINIMIZE);
                return 0;
            }
            if (PtInRect(&r_cls, pt)) {
                if (st->page != WizardPage::Installing) {
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            break;
        }

        case WM_PAINT: {
            PAINTSTRUCT ps{};
            HDC hdc = BeginPaint(hwnd, &ps);
            RECT rc{};
            GetClientRect(hwnd, &rc);

            // Base canvas
            FillRect(hdc, &rc, st ? st->br_bg : reinterpret_cast<HBRUSH>(GetStockObject(BLACK_BRUSH)));

            if (st) {
                // Top title bar (#19191C)
                RECT top_rc{0, 0, rc.right, st->sx(44)};
                FillRect(hdc, &top_rc, st->br_surface);

                // Footer bar (#19191C)
                RECT foot_rc{0, st->sx(332), rc.right, rc.bottom};
                FillRect(hdc, &foot_rc, st->br_surface);

                // 1px hairline dividers + outer 1px border
                HPEN pen = CreatePen(PS_SOLID, 1, COL_BORDER);
                HGDIOBJ old_pen = SelectObject(hdc, pen);
                HGDIOBJ old_br = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                MoveToEx(hdc, 0, st->sx(44), nullptr);
                LineTo(hdc, rc.right, st->sx(44));
                MoveToEx(hdc, 0, st->sx(332), nullptr);
                LineTo(hdc, rc.right, st->sx(332));
                Rectangle(hdc, 0, 0, rc.right, rc.bottom);
                SelectObject(hdc, old_br);
                SelectObject(hdc, old_pen);
                DeleteObject(pen);

                // Top bar app badge ("E") + title + version pill
                RECT badge{st->sx(16), st->sx(11), st->sx(38), st->sx(33)};
                draw_round_rect(hdc, badge, st->sx(5), COL_BTN_PRI, COL_BORDER_PRI);
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COL_TEXT_PRI);
                HGDIOBJ old_f = SelectObject(hdc, st->font_bold);
                DrawTextW(hdc, L"E", -1, &badge, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

                RECT app_rc{st->sx(46), 0, st->sx(220), st->sx(44)};
                DrawTextW(hdc, L"EditorHub Setup", -1, &app_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                // Minimize & Close buttons
                const RECT r_min = title_min_rect(st, rc.right);
                const RECT r_cls = title_close_rect(st, rc.right);
                if (st->hover_min) {
                    HBRUSH hbr = CreateSolidBrush(COL_BTN_SEC_HOV);
                    FillRect(hdc, &r_min, hbr);
                    DeleteObject(hbr);
                }
                if (st->hover_close) {
                    HBRUSH hbr = CreateSolidBrush(COL_CLOSE_HOV);
                    FillRect(hdc, &r_cls, hbr);
                    DeleteObject(hbr);
                }
                SelectObject(hdc, st->font_normal);
                SetTextColor(hdc, COL_TEXT_SEC);
                DrawTextW(hdc, L"\u2014", -1, const_cast<RECT*>(&r_min), DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SetTextColor(hdc, st->hover_close ? COL_TEXT_PRI : COL_TEXT_SEC);
                DrawTextW(hdc, L"\u00D7", -1, const_cast<RECT*>(&r_cls), DT_CENTER | DT_VCENTER | DT_SINGLELINE);

                // Hero section title + mode pill
                const wchar_t* hero = st->opts.is_upgrade
                    ? tr(L"升级 EditorHub v1.0.1", L"Upgrade EditorHub v1.0.1")
                    : tr(L"安装 EditorHub v1.0.1", L"Install EditorHub v1.0.1");
                if (st->page == WizardPage::Installing) {
                    hero = st->opts.is_upgrade
                        ? tr(L"正在升级 EditorHub", L"Upgrading EditorHub")
                        : tr(L"正在安装 EditorHub", L"Installing EditorHub");
                } else if (st->page == WizardPage::Complete) {
                    hero = st->install_succeeded
                        ? (st->opts.is_upgrade ? tr(L"升级完成", L"Upgrade Complete") : tr(L"安装完成", L"Installation Complete"))
                        : tr(L"安装失败", L"Installation Failed");
                }

                SelectObject(hdc, st->font_title);
                SetTextColor(hdc, COL_TEXT_PRI);
                RECT hero_rc{st->sx(28), st->sx(66), st->sx(532), st->sx(98)};
                DrawTextW(hdc, hero, -1, &hero_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                // Input box border on Options page
                if (st->page == WizardPage::Options) {
                    RECT edit_box{st->sx(28), st->sx(196), st->sx(438), st->sx(226)};
                    draw_round_rect(hdc, edit_box, st->sx(6), COL_INPUT_BG, COL_BORDER);
                }

                // Sleek monochrome progress bar on Installing page
                if (st->page == WizardPage::Installing) {
                    RECT bar_bg{st->sx(28), st->sx(202), st->sx(532), st->sx(210)};
                    draw_round_rect(hdc, bar_bg, st->sx(4), COL_INPUT_BG, COL_BORDER);
                    const int fill_w = (bar_bg.right - bar_bg.left) * std::clamp(st->progress_pct, 0, 100) / 100;
                    if (fill_w > st->sx(4)) {
                        RECT bar_fg{bar_bg.left, bar_bg.top, bar_bg.left + fill_w, bar_bg.bottom};
                        draw_round_rect(hdc, bar_fg, st->sx(4), COL_PROG_FILL, COL_PROG_FILL);
                    }
                    std::wstring pct_str = std::to_wstring(st->progress_pct) + L"%";
                    RECT pct_rc{st->sx(460), st->sx(168), st->sx(532), st->sx(190)};
                    SelectObject(hdc, st->font_bold);
                    SetTextColor(hdc, COL_TEXT_PRI);
                    DrawTextW(hdc, pct_str.c_str(), -1, &pct_rc, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
                }

                SelectObject(hdc, old_f);
            }

            EndPaint(hwnd, &ps);
            return 0;
        }

        case WM_COMMAND: {
            if (!st) break;
            const int id = LOWORD(wp);
            if (toggle_checkbox_for_id(st, id)) {
                HWND h_ctl = reinterpret_cast<HWND>(lp);
                if (h_ctl) {
                    InvalidateRect(h_ctl, nullptr, FALSE);
                }
                return 0;
            }
            if (id == IDC_BROWSE_BTN) {
                browse_for_install_folder(hwnd, st);
                return 0;
            }
            if (id == IDC_BTN_PRIMARY) {
                if (st->page == WizardPage::Options) {
                    const auto running = find_running_editorhub_pids();
                    if (!running.empty()) {
                        const int ans = MessageBoxW(
                            hwnd,
                            tr(L"检测到 EditorHub 正在运行。\n\n是否先关闭正在运行的 EditorHub 再继续安装？\n\n选择“是”将关闭程序并继续；选择“否”将取消本次安装。",
                               L"EditorHub is currently running.\n\nClose the running EditorHub and continue installation?\n\nChoose Yes to close it and proceed, or No to cancel."),
                            tr(L"检测到程序正在运行", L"EditorHub Running"),
                            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON1);
                        if (ans != IDYES) {
                            return 0;
                        }
                        if (!close_running_editorhub_processes(running)) {
                            MessageBoxW(
                                hwnd,
                                tr(L"无法自动关闭正在运行的 EditorHub，请手动关闭后重试。",
                                   L"Unable to close running EditorHub automatically. Please close it manually and retry."),
                                tr(L"无法继续安装", L"Cannot Continue"),
                                MB_OK | MB_ICONWARNING);
                            return 0;
                        }
                    }
                    start_install_worker(hwnd, st);
                } else if (st->page == WizardPage::Complete) {
                    const bool want_launch = st->install_succeeded && st->opts.launch_after;
                    if (want_launch) {
                        launch_installed_app(st->opts.install_dir);
                    }
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            if (id == IDC_BTN_CANCEL && st->page != WizardPage::Installing) {
                DestroyWindow(hwnd);
                return 0;
            }
            break;
        }

        case WM_INSTALL_PROGRESS: {
            if (st) {
                st->progress_pct = static_cast<int>(wp);
                std::wstring msg_text;
                {
                    std::lock_guard<std::mutex> lock(st->mu);
                    msg_text = st->pending_status;
                }
                SetWindowTextW(st->h_status_label, msg_text.c_str());
                RECT prog_rc{st->sx(28), st->sx(168), st->sx(532), st->sx(216)};
                InvalidateRect(hwnd, &prog_rc, FALSE);
            }
            return 0;
        }

        case WM_INSTALL_DONE: {
            if (st) {
                const int rc = static_cast<int>(wp);
                st->install_succeeded = (rc == 0);
                if (st->worker.joinable()) {
                    st->worker.join();
                }
                apply_wizard_page(hwnd, st, WizardPage::Complete);
            }
            return 0;
        }

        case WM_CLOSE: {
            if (st && st->page == WizardPage::Installing) {
                return 0;
            }
            DestroyWindow(hwnd);
            return 0;
        }

        case WM_DESTROY: {
            if (st) {
                if (st->worker.joinable()) {
                    st->worker.join();
                }
                if (st->font_normal) DeleteObject(st->font_normal);
                if (st->font_bold) DeleteObject(st->font_bold);
                if (st->font_title) DeleteObject(st->font_title);
                if (st->font_small) DeleteObject(st->font_small);
                if (st->br_bg) DeleteObject(st->br_bg);
                if (st->br_surface) DeleteObject(st->br_surface);
                if (st->br_input) DeleteObject(st->br_input);
            }
            PostQuitMessage(0);
            return 0;
        }

        default:
            break;
    }

    return DefWindowProcW(hwnd, msg, wp, lp);
}

} // namespace

int run_installer_self_test() {
    WizardState st;
    st.opts.install_dir = L"C:\\Temp\\EditorHubTest";
    if (!checkbox_state_for_id(&st, IDC_CHK_DESKTOP) ||
        !checkbox_state_for_id(&st, IDC_CHK_STARTMENU) ||
        !checkbox_state_for_id(&st, IDC_CHK_ASSOC_PROJ) ||
        !checkbox_state_for_id(&st, IDC_CHK_LAUNCH)) {
        return 21;
    }
    for (int id : {IDC_CHK_DESKTOP, IDC_CHK_STARTMENU, IDC_CHK_ASSOC_PROJ, IDC_CHK_LAUNCH}) {
        if (!toggle_checkbox_for_id(&st, id) || checkbox_state_for_id(&st, id)) {
            return 22;
        }
        if (!toggle_checkbox_for_id(&st, id) || !checkbox_state_for_id(&st, id)) {
            return 23;
        }
    }
    const std::filesystem::path app_exe = st.opts.install_dir / L"EditorHub.exe";
    const std::filesystem::path un_cmd = st.opts.install_dir / L"Uninstall.cmd";
    const std::wstring ps_all = build_post_install_ps_script(st.opts, app_exe, un_cmd, false);
    if (ps_all.find(L"Desktop") == std::wstring::npos ||
        ps_all.find(L"Programs") == std::wstring::npos ||
        ps_all.find(L"EditorHub.Project") == std::wstring::npos) {
        return 24;
    }
    st.opts.create_desktop_shortcut = false;
    st.opts.create_start_menu = false;
    st.opts.associate_proj = false;
    const std::wstring ps_none = build_post_install_ps_script(st.opts, app_exe, un_cmd, false);
    if (ps_none.find(L"Desktop") != std::wstring::npos ||
        ps_none.find(L"Programs") != std::wstring::npos ||
        ps_none.find(L"EditorHub.Project") != std::wstring::npos) {
        return 25;
    }
    return 0;
}

int WINAPI wWinMain(HINSTANCE hinst, HINSTANCE, PWSTR, int ncmdshow) {
    enable_per_monitor_dpi();

    int argc = 0;
    LPWSTR* argv = CommandLineToArgvW(GetCommandLineW(), &argc);

    InstallOptions opts;
    bool has_install_dir_arg = false;
    bool has_no_launch_arg = false;
    bool self_test = false;

    for (int i = 1; i < argc; ++i) {
        const std::wstring arg = argv[i];
        if (arg == L"--self-test") {
            self_test = true;
        } else if (arg == L"--silent" || arg == L"/S" || arg == L"/s") {
            opts.silent = true;
        } else if (arg == L"--no-launch") {
            opts.launch_after = false;
            has_no_launch_arg = true;
        } else if (arg == L"--no-shortcut") {
            opts.create_desktop_shortcut = false;
            opts.create_start_menu = false;
        } else if (arg == L"--install-dir" && i + 1 < argc) {
            opts.install_dir = argv[++i];
            has_install_dir_arg = true;
        }
    }
    if (argv) {
        LocalFree(argv);
    }
    if (self_test) {
        return run_installer_self_test();
    }

    if (opts.install_dir.empty()) {
        opts.install_dir = default_install_dir();
    }
    detect_existing_installation(opts, !has_install_dir_arg);

    // Headless automation mode: `--silent` or explicit `--install-dir ... --no-launch`
    if (opts.silent || (has_install_dir_arg && has_no_launch_arg)) {
        std::wstring err;
        const int rc = perform_install(opts, nullptr, err);
        if (rc == 0 && opts.launch_after) {
            launch_installed_app(opts.install_dir);
        }
        return rc;
    }

    (void)CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    INITCOMMONCONTROLSEX icc{};
    icc.dwSize = sizeof(icc);
    icc.dwICC = ICC_STANDARD_CLASSES;
    InitCommonControlsEx(&icc);

    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = wizard_wnd_proc;
    wc.hInstance = hinst;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    wc.hIcon = LoadIconW(nullptr, IDI_APPLICATION);
    wc.hbrBackground = CreateSolidBrush(COL_BG);
    wc.lpszClassName = kWindowClass;
    if (!RegisterClassExW(&wc)) {
        CoUninitialize();
        return 10;
    }

    WizardState state;
    state.opts = opts;
    HDC screen_dc = GetDC(nullptr);
    if (screen_dc) {
        state.dpi = static_cast<UINT>(GetDeviceCaps(screen_dc, LOGPIXELSX));
        ReleaseDC(nullptr, screen_dc);
    }

    const int win_w = state.sx(560);
    const int win_h = state.sx(400);
    const int screen_w = GetSystemMetrics(SM_CXSCREEN);
    const int screen_h = GetSystemMetrics(SM_CYSCREEN);
    const int pos_x = std::max(0, (screen_w - win_w) / 2);
    const int pos_y = std::max(0, (screen_h - win_h) / 2);

    HWND hwnd = CreateWindowExW(
        0,
        kWindowClass,
        L"EditorHub v1.0.1 Setup",
        WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
        pos_x,
        pos_y,
        win_w,
        win_h,
        nullptr,
        nullptr,
        hinst,
        &state);

    if (!hwnd) {
        CoUninitialize();
        return 11;
    }

    enable_win11_rounded_corners(hwnd);
    ShowWindow(hwnd, ncmdshow);
    UpdateWindow(hwnd);

    MSG msg{};
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (!IsDialogMessageW(hwnd, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    CoUninitialize();
    return 0;
}
