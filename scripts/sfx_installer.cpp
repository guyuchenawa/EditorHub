// Minimal native Windows C++20 Self-Extracting Installer Stub for EditorHub.
// Layout of Setup EXE: [stub.exe bytes][payload.zip bytes][uint64_t payload_size][8-byte magic "NLESFX01"]

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <shellapi.h>

#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>
#include <vector>

namespace {

constexpr char kMagic[8] = {'N', 'L', 'E', 'S', 'F', 'X', '0', '1'};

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

} // namespace

int WINAPI wWinMain(HINSTANCE, HINSTANCE, PWSTR, int) {
    int argc = 0;
    LPWSTR* argv = CommandLineToArgvW(GetCommandLineW(), &argc);

    bool no_launch = false;
    bool no_shortcut = false;
    std::filesystem::path install_dir;

    for (int i = 1; i < argc; ++i) {
        const std::wstring arg = argv[i];
        if (arg == L"--no-launch") {
            no_launch = true;
        } else if (arg == L"--no-shortcut") {
            no_shortcut = true;
        } else if (arg == L"--install-dir" && i + 1 < argc) {
            install_dir = argv[++i];
        }
    }
    if (argv) {
        LocalFree(argv);
    }

    if (install_dir.empty()) {
        const std::wstring local_app = get_env_w(L"LOCALAPPDATA");
        install_dir = local_app.empty()
            ? (std::filesystem::temp_directory_path() / L"EditorHub")
            : (std::filesystem::path(local_app) / L"EditorHub");
    }

    const std::filesystem::path self_path = get_self_path();
    std::ifstream in(self_path, std::ios::binary | std::ios::ate);
    if (!in.is_open()) {
        return 2;
    }

    const std::streamoff total_size = in.tellg();
    if (total_size < 16) {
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
        if (!no_launch) {
            MessageBoxW(nullptr, L"Invalid or corrupted EditorHub installer payload.", L"EditorHub Setup", MB_ICONERROR);
        }
        return 4;
    }

    std::error_code ec;
    std::filesystem::create_directories(install_dir, ec);
    if (ec) {
        return 5;
    }

    const std::filesystem::path temp_zip =
        std::filesystem::temp_directory_path() / L"EditorHub_payload.zip";
    {
        std::ofstream out(temp_zip, std::ios::binary | std::ios::trunc);
        if (!out.is_open()) {
            return 6;
        }
        in.seekg(total_size - 16 - static_cast<std::streamoff>(payload_size), std::ios::beg);
        std::vector<char> chunk(1024 * 1024);
        uint64_t remaining = payload_size;
        while (remaining > 0) {
            const size_t to_read = static_cast<size_t>(std::min<uint64_t>(chunk.size(), remaining));
            in.read(chunk.data(), static_cast<std::streamsize>(to_read));
            const std::streamsize got = in.gcount();
            if (got <= 0) {
                return 7;
            }
            out.write(chunk.data(), got);
            remaining -= static_cast<uint64_t>(got);
        }
    }

    const std::wstring extract_cmd =
        L"tar.exe -xf \"" + temp_zip.wstring() + L"\" -C \"" + install_dir.wstring() + L"\"";
    const int tar_rc = run_hidden_cmd(extract_cmd);
    std::filesystem::remove(temp_zip, ec);
    if (tar_rc != 0) {
        if (!no_launch) {
            MessageBoxW(nullptr, L"Failed to extract EditorHub files.", L"EditorHub Setup", MB_ICONERROR);
        }
        return 8;
    }

    const std::filesystem::path app_exe = install_dir / L"EditorHub.exe";
    const std::filesystem::path uninstall_cmd = install_dir / L"Uninstall.cmd";

    // Write clean self-contained per-user uninstaller script inside install_dir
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

    if (!no_shortcut) {
        const std::wstring ps_cmd =
            L"powershell.exe -NoProfile -ExecutionPolicy Bypass -Command \""
            L"$ws = New-Object -ComObject WScript.Shell; "
            L"$desk = [Environment]::GetFolderPath('Desktop'); "
            L"$lnk = $ws.CreateShortcut($desk + '\\EditorHub.lnk'); "
            L"$lnk.TargetPath = '" + app_exe.wstring() + L"'; "
            L"$lnk.WorkingDirectory = '" + install_dir.wstring() + L"'; "
            L"$lnk.Save(); "
            L"$smDir = Join-Path ([Environment]::GetFolderPath('Programs')) 'EditorHub'; "
            L"New-Item -ItemType Directory -Force -Path $smDir | Out-Null; "
            L"$smLnk = $ws.CreateShortcut((Join-Path $smDir 'EditorHub.lnk')); "
            L"$smLnk.TargetPath = '" + app_exe.wstring() + L"'; "
            L"$smLnk.WorkingDirectory = '" + install_dir.wstring() + L"'; "
            L"$smLnk.Save(); "
            L"$unLnk = $ws.CreateShortcut((Join-Path $smDir 'Uninstall EditorHub.lnk')); "
            L"$unLnk.TargetPath = '" + uninstall_cmd.wstring() + L"'; "
            L"$unLnk.WorkingDirectory = '" + install_dir.wstring() + L"'; "
            L"$unLnk.Save(); "
            L"$reg = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\EditorHub'; "
            L"New-Item -Path $reg -Force | Out-Null; "
            L"Set-ItemProperty -Path $reg -Name 'DisplayName' -Value 'EditorHub'; "
            L"Set-ItemProperty -Path $reg -Name 'DisplayVersion' -Value '1.0.0'; "
            L"Set-ItemProperty -Path $reg -Name 'Publisher' -Value 'EditorHub'; "
            L"Set-ItemProperty -Path $reg -Name 'InstallLocation' -Value '" + install_dir.wstring() + L"'; "
            L"Set-ItemProperty -Path $reg -Name 'DisplayIcon' -Value '" + app_exe.wstring() + L"'; "
            L"Set-ItemProperty -Path $reg -Name 'UninstallString' -Value 'cmd.exe /c \\\"" + uninstall_cmd.wstring() + L"\\\"'; "
            L"Set-ItemProperty -Path $reg -Name 'NoModify' -Type DWord -Value 1; "
            L"Set-ItemProperty -Path $reg -Name 'NoRepair' -Type DWord -Value 1\"";
        run_hidden_cmd(ps_cmd);
    }

    if (!no_launch) {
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

    return 0;
}
