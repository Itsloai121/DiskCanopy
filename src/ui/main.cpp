// Entry point. Also offers a window-less mode for scripts:
//   DiskCanopy.exe --export report.csv "C:\Folder" [--files] [--depth N]
//   DiskCanopy.exe --save today.dcscan "C:\Folder"
#include "app.h"

#include <shellapi.h>
#include <shlobj.h>

static std::wstring dataFolder() {
    PWSTR p = nullptr;
    std::wstring r;
    if (SUCCEEDED(SHGetKnownFolderPath(FOLDERID_RoamingAppData, 0, nullptr, &p))) r = std::wstring(p) + L"\\DiskCanopy";
    CoTaskMemFree(p);
    return r;
}

int WINAPI wWinMain(HINSTANCE inst, HINSTANCE, PWSTR, int) {
    // Load system libraries from System32 only, never from the folder the program happens to be in.
    SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    SetErrorMode(SEM_FAILCRITICALERRORS);
    if (FAILED(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE))) return 1;

    int argc = 0;
    wchar_t** argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    std::vector<std::wstring> paths;
    std::wstring report, snapshot, script, data = dataFolder();
    dc::ReportOptions opt;
    for (int i = 1; i < argc; ++i) {
        const std::wstring a = argv[i];
        const bool more = i + 1 < argc;
        if (a == L"--export" && more) report = argv[++i];
        else if (a == L"--save" && more) snapshot = argv[++i];
        else if (a == L"--files") opt.files = true;
        else if (a == L"--depth" && more) opt.maxDepth = _wtoi(argv[++i]);
#ifdef DC_UITEST
        else if (a == L"--script" && more) script = argv[++i];
        else if (a == L"--data" && more) data = argv[++i];
#endif
        else paths.push_back(a);
    }
    LocalFree(argv);
    // Accept relative names and forward slashes; the file functions expect full Windows paths.
    for (std::wstring* p : {&report, &snapshot, &data}) *p = dc::normalizeRoot(*p);
    for (std::wstring& p : paths) p = dc::normalizeRoot(p);

    if (!report.empty() || !snapshot.empty()) {
        if (paths.empty()) return 2;
        dc::Scan scan(paths[0], {});
        scan.start();
        scan.wait();
        std::wstring err;
        if (scan.state() != dc::ScanState::Done) return 3;
        opt.format = dc::reportFormatFor(report);
        if (!report.empty() && !dc::exportTree(scan, 0, opt, report, err)) return 4;
        if (!snapshot.empty() && !dc::saveSnapshot(scan, snapshot, err)) return 4;
        return 0;
    }

    CreateDirectoryW(data.c_str(), nullptr);
    int result = 0;
    {
        ui::App app;
        if (!app.create(inst, script.empty(), data)) {
            MessageBoxW(nullptr, L"DiskCanopy could not start its window.", L"DiskCanopy", MB_ICONERROR);
            return 1;
        }
        for (const auto& p : paths) {
            if (dc::equalsNoCase(dc::extensionOf(p), L"dcscan")) app.openSaved(p);
            else app.startScan(p);
        }
#ifdef DC_UITEST
        result = app.runScript(script);
#else
        result = app.loop();
#endif
    }
    CoUninitialize();
    return result;
}
