// Standard Native Win32 GUI Installation Wizard + Self-Extracting Installer for EditorHub.
// Layout of Setup EXE: [stub.exe bytes][payload.zip bytes][uint64_t payload_size][8-byte magic "NLESFX01"]
//
// Interactive mode (double-click):
//   Page 1: Welcome & Install Options (Install directory + Browse..., Desktop / Start Menu shortcuts)
//   Page 2: Installing (Background worker thread + native Win32 progress bar + live status)
//   Page 3: Complete (Optional "Launch EditorHub now" checkbox + Finish button)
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
constexpr wchar_t kWindowClass[] = L"EditorHubSetupWizardWnd";

constexpr UINT WM_INSTALL_PROGRESS = WM_APP + 1;
constexpr UINT WM_INSTALL_DONE = WM_APP + 2;

enum ControlId : int {
    IDC_DIR_EDIT = 101,
    IDC_BROWSE_BTN = 102,
    IDC_CHK_DESKTOP = 103,
    IDC_CHK_STARTMENU = 104,
    IDC_PROGRESS_BAR = 105,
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
    bool launch_after = true;
    bool silent = false;
};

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

    emit(5, L"Verifying installer package...");
    const std::filesystem::path self_path = get_self_path();
    std::ifstream in(self_path, std::ios::binary | std::ios::ate);
    if (!in.is_open()) {
        error_out = L"Unable to open installer executable.";
        return 2;
    }

    const std::streamoff total_size = in.tellg();
    if (total_size < 16) {
        error_out = L"Invalid installer payload (file too small).";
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
        error_out = L"Invalid or corrupted EditorHub installer payload.";
        return 4;
    }

    std::error_code ec;
    std::filesystem::create_directories(opts.install_dir, ec);
    if (ec) {
        error_out = L"Cannot create installation folder:\n" + opts.install_dir.wstring();
        return 5;
    }

    emit(10, L"Preparing archive payload...");
    const std::filesystem::path temp_zip =
        std::filesystem::temp_directory_path() / L"EditorHub_payload.zip";
    {
        std::ofstream out(temp_zip, std::ios::binary | std::ios::trunc);
        if (!out.is_open()) {
            error_out = L"Cannot write temporary extraction archive.";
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
                error_out = L"Unexpected end of file while reading payload.";
                return 7;
            }
            out.write(chunk.data(), got);
            remaining -= static_cast<uint64_t>(got);
            copied += static_cast<uint64_t>(got);
            const int pct = 10 + static_cast<int>((copied * 35) / payload_size);
            emit(pct, L"Reading embedded package...");
        }
    }

    emit(50, L"Extracting EditorHub files and FFmpeg runtime...");
    const std::wstring extract_cmd =
        L"tar.exe -xf \"" + temp_zip.wstring() + L"\" -C \"" + opts.install_dir.wstring() + L"\"";
    const int tar_rc = run_hidden_cmd(extract_cmd);
    std::filesystem::remove(temp_zip, ec);
    if (tar_rc != 0) {
        error_out = L"Failed to extract EditorHub files to:\n" + opts.install_dir.wstring();
        return 8;
    }

    emit(82, L"Creating uninstaller...");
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

    if (opts.create_desktop_shortcut || opts.create_start_menu) {
        emit(90, L"Creating shortcuts & registering application...");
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
                L"$unLnk.Save(); "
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

        const std::wstring ps_cmd =
            L"powershell.exe -NoProfile -ExecutionPolicy Bypass -Command \"" + ps_body + L"\"";
        run_hidden_cmd(ps_cmd);
    }

    emit(100, L"Installation complete!");
    return 0;
}

struct WizardState {
    InstallOptions opts;
    WizardPage page = WizardPage::Options;
    HFONT font_normal = nullptr;
    HFONT font_bold = nullptr;
    HFONT font_title = nullptr;

    HWND h_body_desc = nullptr;
    HWND h_dir_label = nullptr;
    HWND h_dir_edit = nullptr;
    HWND h_browse_btn = nullptr;
    HWND h_chk_desktop = nullptr;
    HWND h_chk_startmenu = nullptr;
    HWND h_progress = nullptr;
    HWND h_status_label = nullptr;
    HWND h_done_path = nullptr;
    HWND h_chk_launch = nullptr;
    HWND h_btn_primary = nullptr;
    HWND h_btn_cancel = nullptr;

    std::mutex mu;
    std::wstring pending_status;
    std::wstring error_message;
    std::thread worker;
    bool worker_started = false;
    bool install_succeeded = false;
};

void set_ctrl_visible(HWND h, bool show) {
    if (h) {
        ShowWindow(h, show ? SW_SHOW : SW_HIDE);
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

    set_ctrl_visible(st->h_progress, is_inst);
    set_ctrl_visible(st->h_status_label, is_inst);

    set_ctrl_visible(st->h_done_path, is_done);
    set_ctrl_visible(st->h_chk_launch, is_done && st->install_succeeded);

    if (is_opts) {
        SetWindowTextW(st->h_btn_primary, L"Install");
        EnableWindow(st->h_btn_primary, TRUE);
        EnableWindow(st->h_btn_cancel, TRUE);
        SetWindowTextW(st->h_btn_cancel, L"Cancel");
    } else if (is_inst) {
        SetWindowTextW(st->h_btn_primary, L"Installing...");
        EnableWindow(st->h_btn_primary, FALSE);
        EnableWindow(st->h_btn_cancel, FALSE);
    } else if (is_done) {
        SetWindowTextW(st->h_btn_primary, L"Finish");
        EnableWindow(st->h_btn_primary, TRUE);
        EnableWindow(st->h_btn_cancel, FALSE);
        ShowWindow(st->h_btn_cancel, SW_HIDE);

        if (st->install_succeeded) {
            const std::wstring summary =
                L"EditorHub v" + std::wstring(kVersionW) +
                L" has been successfully installed.\r\n\r\nInstallation folder:\r\n" +
                st->opts.install_dir.wstring();
            SetWindowTextW(st->h_done_path, summary.c_str());
        } else {
            std::wstring err;
            {
                std::lock_guard<std::mutex> lock(st->mu);
                err = st->error_message;
            }
            const std::wstring summary = L"Installation failed:\r\n\r\n" + err;
            SetWindowTextW(st->h_done_path, summary.c_str());
        }
    }

    InvalidateRect(hwnd, nullptr, TRUE);
}

void browse_for_install_folder(HWND hwnd, WizardState* st) {
    BROWSEINFOW bi{};
    bi.hwndOwner = hwnd;
    bi.lpszTitle = L"Select installation folder for EditorHub:";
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
    }
    CoTaskMemFree(pidl);
}

void start_install_worker(HWND hwnd, WizardState* st) {
    wchar_t dir_buf[MAX_PATH * 4]{};
    GetWindowTextW(st->h_dir_edit, dir_buf, static_cast<int>(std::size(dir_buf)));
    std::wstring dir_str(dir_buf);
    while (!dir_str.empty() && (dir_str.back() == L' ' || dir_str.back() == L'\t')) {
        dir_str.pop_back();
    }
    if (dir_str.empty()) {
        MessageBoxW(hwnd, L"Please enter a valid installation folder.", L"EditorHub Setup", MB_ICONWARNING);
        return;
    }

    st->opts.install_dir = std::filesystem::path(dir_str);
    st->opts.create_desktop_shortcut =
        (SendMessageW(st->h_chk_desktop, BM_GETCHECK, 0, 0) == BST_CHECKED);
    st->opts.create_start_menu =
        (SendMessageW(st->h_chk_startmenu, BM_GETCHECK, 0, 0) == BST_CHECKED);

    SendMessageW(st->h_progress, PBM_SETPOS, 0, 0);
    SetWindowTextW(st->h_status_label, L"Starting installation...");
    apply_wizard_page(hwnd, st, WizardPage::Installing);

    st->worker_started = true;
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
            st->error_message = err.empty() ? L"Unknown installation error." : err;
        }
        PostMessageW(hwnd, WM_INSTALL_DONE, static_cast<WPARAM>(rc), 0);
    });
}

LRESULT CALLBACK wizard_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    auto* st = reinterpret_cast<WizardState*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));

    switch (msg) {
        case WM_CREATE: {
            auto* cs = reinterpret_cast<CREATESTRUCTW*>(lp);
            st = reinterpret_cast<WizardState*>(cs->lpCreateParams);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(st));

            st->font_normal = CreateFontW(
                -14, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
            st->font_bold = CreateFontW(
                -15, 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
            st->font_title = CreateFontW(
                -20, 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");

            auto set_font = [&](HWND h, HFONT f) {
                SendMessageW(h, WM_SETFONT, reinterpret_cast<WPARAM>(f), TRUE);
            };

            // Page 1: Options controls
            st->h_body_desc = CreateWindowExW(
                0, L"STATIC",
                L"This wizard will install EditorHub (Video, Audio & MIDI, Picture Studio) on your computer.\r\n"
                L"Choose the installation folder and click Install to continue.",
                WS_CHILD | WS_VISIBLE,
                24, 92, 460, 42, hwnd, reinterpret_cast<HMENU>(IDC_BODY_DESC), cs->hInstance, nullptr);
            set_font(st->h_body_desc, st->font_normal);

            st->h_dir_label = CreateWindowExW(
                0, L"STATIC", L"Destination Folder:",
                WS_CHILD | WS_VISIBLE,
                24, 146, 200, 20, hwnd, reinterpret_cast<HMENU>(IDC_DIR_LABEL), cs->hInstance, nullptr);
            set_font(st->h_dir_label, st->font_bold);

            st->h_dir_edit = CreateWindowExW(
                WS_EX_CLIENTEDGE, L"EDIT", st->opts.install_dir.wstring().c_str(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL,
                24, 170, 368, 26, hwnd, reinterpret_cast<HMENU>(IDC_DIR_EDIT), cs->hInstance, nullptr);
            set_font(st->h_dir_edit, st->font_normal);

            st->h_browse_btn = CreateWindowExW(
                0, L"BUTTON", L"Browse...",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
                400, 170, 84, 26, hwnd, reinterpret_cast<HMENU>(IDC_BROWSE_BTN), cs->hInstance, nullptr);
            set_font(st->h_browse_btn, st->font_normal);

            st->h_chk_desktop = CreateWindowExW(
                0, L"BUTTON", L"Create Desktop shortcut",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
                24, 212, 360, 22, hwnd, reinterpret_cast<HMENU>(IDC_CHK_DESKTOP), cs->hInstance, nullptr);
            set_font(st->h_chk_desktop, st->font_normal);
            SendMessageW(
                st->h_chk_desktop, BM_SETCHECK,
                st->opts.create_desktop_shortcut ? BST_CHECKED : BST_UNCHECKED, 0);

            st->h_chk_startmenu = CreateWindowExW(
                0, L"BUTTON", L"Create Start Menu shortcuts && Uninstall entry",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
                24, 240, 400, 22, hwnd, reinterpret_cast<HMENU>(IDC_CHK_STARTMENU), cs->hInstance, nullptr);
            set_font(st->h_chk_startmenu, st->font_normal);
            SendMessageW(
                st->h_chk_startmenu, BM_SETCHECK,
                st->opts.create_start_menu ? BST_CHECKED : BST_UNCHECKED, 0);

            // Page 2: Installing controls
            st->h_status_label = CreateWindowExW(
                0, L"STATIC", L"Preparing installation...",
                WS_CHILD,
                24, 130, 460, 24, hwnd, reinterpret_cast<HMENU>(IDC_STATUS_LABEL), cs->hInstance, nullptr);
            set_font(st->h_status_label, st->font_normal);

            st->h_progress = CreateWindowExW(
                0, PROGRESS_CLASSW, nullptr,
                WS_CHILD | PBS_SMOOTH,
                24, 164, 460, 24, hwnd, reinterpret_cast<HMENU>(IDC_PROGRESS_BAR), cs->hInstance, nullptr);
            SendMessageW(st->h_progress, PBM_SETRANGE32, 0, 100);

            // Page 3: Complete controls
            st->h_done_path = CreateWindowExW(
                0, L"STATIC", L"",
                WS_CHILD,
                24, 102, 460, 96, hwnd, reinterpret_cast<HMENU>(IDC_DONE_PATH), cs->hInstance, nullptr);
            set_font(st->h_done_path, st->font_normal);

            st->h_chk_launch = CreateWindowExW(
                0, L"BUTTON", L"Launch EditorHub now",
                WS_CHILD | WS_TABSTOP | BS_AUTOCHECKBOX,
                24, 214, 300, 24, hwnd, reinterpret_cast<HMENU>(IDC_CHK_LAUNCH), cs->hInstance, nullptr);
            set_font(st->h_chk_launch, st->font_normal);
            SendMessageW(
                st->h_chk_launch, BM_SETCHECK,
                st->opts.launch_after ? BST_CHECKED : BST_UNCHECKED, 0);

            // Footer action buttons
            st->h_btn_primary = CreateWindowExW(
                0, L"BUTTON", L"Install",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
                302, 300, 88, 28, hwnd, reinterpret_cast<HMENU>(IDC_BTN_PRIMARY), cs->hInstance, nullptr);
            set_font(st->h_btn_primary, st->font_normal);

            st->h_btn_cancel = CreateWindowExW(
                0, L"BUTTON", L"Cancel",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
                398, 300, 86, 28, hwnd, reinterpret_cast<HMENU>(IDC_BTN_CANCEL), cs->hInstance, nullptr);
            set_font(st->h_btn_cancel, st->font_normal);

            apply_wizard_page(hwnd, st, WizardPage::Options);
            return 0;
        }

        case WM_PAINT: {
            PAINTSTRUCT ps{};
            HDC hdc = BeginPaint(hwnd, &ps);
            RECT rc{};
            GetClientRect(hwnd, &rc);

            // Crisp white header banner
            RECT header_rc{0, 0, rc.right, 74};
            HBRUSH white_br = CreateSolidBrush(RGB(255, 255, 255));
            FillRect(hdc, &header_rc, white_br);
            DeleteObject(white_br);

            // Header divider line & footer divider line
            HPEN pen = CreatePen(PS_SOLID, 1, RGB(214, 214, 214));
            HPEN old_pen = reinterpret_cast<HPEN>(SelectObject(hdc, pen));
            MoveToEx(hdc, 0, 74, nullptr);
            LineTo(hdc, rc.right, 74);
            MoveToEx(hdc, 0, 284, nullptr);
            LineTo(hdc, rc.right, 284);
            SelectObject(hdc, old_pen);
            DeleteObject(pen);

            if (st) {
                const wchar_t* title = L"EditorHub Setup";
                const wchar_t* subtitle = L"Install EditorHub v1.0.1 — Video, Audio & MIDI, Picture Studio";
                if (st->page == WizardPage::Installing) {
                    title = L"Installing EditorHub";
                    subtitle = L"Please wait while files are extracted and configured...";
                } else if (st->page == WizardPage::Complete) {
                    title = st->install_succeeded ? L"Installation Complete" : L"Installation Failed";
                    subtitle = st->install_succeeded
                        ? L"EditorHub is ready to use on your computer."
                        : L"Review the error message below and try again.";
                }

                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, RGB(24, 24, 28));
                HFONT old_f = reinterpret_cast<HFONT>(SelectObject(hdc, st->font_title));
                RECT title_rc{24, 14, rc.right - 20, 42};
                DrawTextW(hdc, title, -1, &title_rc, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

                SetTextColor(hdc, RGB(96, 96, 104));
                SelectObject(hdc, st->font_normal);
                RECT sub_rc{24, 42, rc.right - 20, 66};
                DrawTextW(hdc, subtitle, -1, &sub_rc, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                SelectObject(hdc, old_f);
            }

            EndPaint(hwnd, &ps);
            return 0;
        }

        case WM_COMMAND: {
            if (!st) {
                break;
            }
            const int id = LOWORD(wp);
            if (id == IDC_BROWSE_BTN) {
                browse_for_install_folder(hwnd, st);
                return 0;
            }
            if (id == IDC_BTN_PRIMARY) {
                if (st->page == WizardPage::Options) {
                    start_install_worker(hwnd, st);
                } else if (st->page == WizardPage::Complete) {
                    const bool want_launch = st->install_succeeded &&
                        (SendMessageW(st->h_chk_launch, BM_GETCHECK, 0, 0) == BST_CHECKED);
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
                const int pct = static_cast<int>(wp);
                SendMessageW(st->h_progress, PBM_SETPOS, pct, 0);
                std::wstring msg_text;
                {
                    std::lock_guard<std::mutex> lock(st->mu);
                    msg_text = st->pending_status;
                }
                SetWindowTextW(st->h_status_label, msg_text.c_str());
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

int WINAPI wWinMain(HINSTANCE hinst, HINSTANCE, PWSTR, int ncmdshow) {
    int argc = 0;
    LPWSTR* argv = CommandLineToArgvW(GetCommandLineW(), &argc);

    InstallOptions opts;
    bool has_install_dir_arg = false;
    bool has_no_launch_arg = false;

    for (int i = 1; i < argc; ++i) {
        const std::wstring arg = argv[i];
        if (arg == L"--silent" || arg == L"/S" || arg == L"/s") {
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

    if (opts.install_dir.empty()) {
        opts.install_dir = default_install_dir();
    }

    // Headless automation mode: `--silent` or explicit `--install-dir ... --no-launch`
    if (opts.silent || (has_install_dir_arg && has_no_launch_arg)) {
        std::wstring err;
        const int rc = perform_install(opts, nullptr, err);
        if (rc == 0 && opts.launch_after) {
            launch_installed_app(opts.install_dir);
        }
        return rc;
    }

    // Standard Native Win32 GUI Installation Wizard
    (void)CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    INITCOMMONCONTROLSEX icc{};
    icc.dwSize = sizeof(icc);
    icc.dwICC = ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES;
    InitCommonControlsEx(&icc);

    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = wizard_wnd_proc;
    wc.hInstance = hinst;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    wc.hIcon = LoadIconW(nullptr, IDI_APPLICATION);
    wc.hbrBackground = reinterpret_cast<HBRUSH>(COLOR_BTNFACE + 1);
    wc.lpszClassName = kWindowClass;
    if (!RegisterClassExW(&wc)) {
        CoUninitialize();
        return 10;
    }

    const int win_w = 516;
    const int win_h = 378;
    const int screen_w = GetSystemMetrics(SM_CXSCREEN);
    const int screen_h = GetSystemMetrics(SM_CYSCREEN);
    const int pos_x = std::max(0, (screen_w - win_w) / 2);
    const int pos_y = std::max(0, (screen_h - win_h) / 2);

    WizardState state;
    state.opts = opts;

    HWND hwnd = CreateWindowExW(
        0,
        kWindowClass,
        L"EditorHub v1.0.1 Setup",
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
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
