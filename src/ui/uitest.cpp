// Drives the real window without ever showing it and writes pictures of it. Only in the test build:
//   .\build.ps1 -UiTest;  .\build\DiskCanopy_uitest.exe --script steps.txt --data some\folder
#ifdef DC_UITEST
#include "app.h"

#include <psapi.h>

#include <fstream>
#include <cmath>
#include <sstream>

namespace ui {

static void pump(int ms) {
    const u64 until = GetTickCount64() + static_cast<u64>(ms);
    do {
        MSG m;
        while (PeekMessageW(&m, nullptr, 0, 0, PM_REMOVE)) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        Sleep(1);
    } while (GetTickCount64() < until);
}

// A made-up drive for pictures, so they never show anyone's real files.
static std::shared_ptr<Scan> demoScan(double growth) {
    auto scan = std::make_shared<Scan>(L"D:\\", ScanOptions{});
    Store& s = scan->store();
    struct Spec {
        const wchar_t* dir;
        const wchar_t* files;  // "name.ext" patterns; # becomes a number
        int count;
        double gb;  // together
        int days;   // newest file
    };
    static const Spec specs[] = {
        {L"Videos\\Holidays", L"beach-#.mp4|mountains-#.mp4|city-walk-#.mov", 26, 61, 40},
        {L"Videos\\Movies", L"film-#.mkv", 14, 48, 200},
        {L"Videos\\Screen recordings", L"recording-#.mp4", 38, 17, 3},
        {L"Games\\Star Harbor\\data", L"pack-#.pak|sounds-#.bank|level-#.bin", 60, 52, 90},
        {L"Games\\Pixel Farm", L"assets-#.pak|game-#.dll", 24, 9, 400},
        {L"Photos\\2024", L"IMG_#.jpg|IMG_#.heic", 900, 14, 750},
        {L"Photos\\2025", L"IMG_#.jpg|RAW_#.dng", 1400, 23, 360},
        {L"Photos\\2026", L"IMG_#.jpg|RAW_#.dng", 1100, 19, 5},
        {L"Music\\Albums", L"track-#.flac|track-#.mp3", 700, 12, 500},
        {L"Documents\\University", L"lecture-#.pdf|notes-#.docx|slides-#.pptx", 420, 4.2, 2},
        {L"Documents\\Work", L"report-#.docx|budget-#.xlsx|scan-#.pdf", 260, 1.9, 12},
        {L"Projects\\robot-arm\\src", L"motor-#.cpp|motor-#.h|control-#.py", 340, 0.2, 1},
        {L"Projects\\robot-arm\\build", L"part-#.obj|debug-#.pdb|robot-#.exe", 130, 6.5, 1},
        {L"Projects\\website\\node_modules", L"module-#.js|types-#.ts|map-#.json", 2600, 2.1, 60},
        {L"Backups", L"backup-#.zip|system-#.iso|phone-#.7z", 9, 44, 120},
        {L"Downloads", L"setup-#.exe|archive-#.zip|paper-#.pdf|clip-#.mp4", 150, 21, 1}};
    u32 seed = 7;
    auto rnd = [&] { return static_cast<double>((seed = seed * 1103515245u + 12345u) >> 8 & 0xFFFF) / 65536.0; };
    auto makeNode = [&](u32 i, u32 parent, const std::wstring& name, u16 flags) {
        Node& n = s.node(i);
        n.parent = parent;
        n.name = s.allocNames(static_cast<u32>(name.size()));
        n.nameLen = static_cast<u16>(name.size());
        n.flags = flags;
        memcpy(s.nameAt(n.name), name.data(), name.size() * sizeof(wchar_t));
    };
    if (!s.count()) s.allocNodes(1);
    makeNode(0, kNone, L"D:\\", kDir);
    const u32 now = unixNow();
    std::function<void(u32, const std::wstring&)> fill = [&](u32 dir, const std::wstring& at) {
        std::vector<std::wstring> subs;
        const Spec* own = nullptr;
        for (const Spec& x : specs) {
            const std::wstring d = x.dir;
            if (d == at) own = &x;
            if (d.size() <= at.size() || (!at.empty() && (d.rfind(at, 0) != 0 || d[at.size()] != L'\\'))) continue;
            const size_t from = at.empty() ? 0 : at.size() + 1;
            const std::wstring sub = d.substr(from, d.find(L'\\', from) - from);
            if (std::find(subs.begin(), subs.end(), sub) == subs.end()) subs.push_back(sub);
        }
        const u32 files = own ? static_cast<u32>(own->count) : 0, n = static_cast<u32>(subs.size()) + files;
        if (!n) return;
        const u32 base = s.allocNodes(n);
        for (u32 i = 0; i < subs.size(); ++i) makeNode(base + i, dir, subs[i], kDir);
        u64 size = 0, alloc = 0;
        u32 newest = 0;
        if (own) {
            const auto names = splitList(own->files, L'|');
            std::vector<double> w(files);
            double sum = 0;
            for (double& x : w) sum += x = 0.15 + std::pow(rnd(), 3.0);
            for (u32 i = 0; i < files; ++i) {
                std::wstring name = names[static_cast<size_t>(rnd() * static_cast<double>(names.size()))];
                name.replace(name.find(L'#'), 1, std::to_wstring(i + 1));
                const u32 k = base + static_cast<u32>(subs.size()) + i;
                makeNode(k, dir, name, 0);
                Node& f = s.node(k);
                f.size = static_cast<u64>(own->gb * growth * w[i] / sum * 1073741824.0);
                f.alloc = (f.size + 4095) / 4096 * 4096;
                f.mtime = f.atime = f.ctime = now - static_cast<u32>((own->days + rnd() * rnd() * 500) * 86400);
                size += f.size;
                alloc += f.alloc;
                newest = std::max(newest, f.mtime);
            }
        }
        s.publishChildren(dir, base, n);
        s.addTotals(dir, size, alloc, files, static_cast<u32>(subs.size()), newest);
        for (u32 i = 0; i < subs.size(); ++i) fill(base + i, at.empty() ? subs[i] : at + L"\\" + subs[i]);
    };
    fill(0, L"");
    scan->method = L"example data";
    scan->markLoaded(now, 0.42);
    return scan;
}

int App::runScript(const std::wstring& file) {
    std::ifstream in(file);
    std::ofstream log(file + L".log");
    std::string line;
    float W = 1320, H = 840;

    auto frame = [&](const std::wstring& out) {
        const UINT pw = static_cast<UINT>(W * scale_), ph = static_cast<UINT>(H * scale_);
        ComPtr<IWICBitmap> bmp;
        ComPtr<ID2D1RenderTarget> rt;
        shared_.wic->CreateBitmap(pw, ph, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bmp);
        const auto props = D2D1::RenderTargetProperties(D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED), 96 * scale_, 96 * scale_);
        if (FAILED(shared_.d2d->CreateWicBitmapRenderTarget(bmp.Get(), props, &rt))) return;
        Gfx g(shared_, rt, scale_);
        rt->BeginDraw();
        paint(g, W, H);
        rt->EndDraw();
        mapBitmap_.Reset();
        mapBitmapOf_ = nullptr;
        if (out.empty()) return;
        ComPtr<IWICStream> st;
        ComPtr<IWICBitmapEncoder> enc;
        ComPtr<IWICBitmapFrameEncode> f;
        shared_.wic->CreateStream(&st);
        if (FAILED(st->InitializeFromFilename(out.c_str(), GENERIC_WRITE))) return;
        shared_.wic->CreateEncoder(GUID_ContainerFormatPng, nullptr, &enc);
        enc->Initialize(st.Get(), WICBitmapEncoderNoCache);
        enc->CreateNewFrame(&f, nullptr);
        f->Initialize(nullptr);
        f->WriteSource(bmp.Get(), nullptr);
        f->Commit();
        enc->Commit();
    };
    // Finds what was drawn under an id, so scripts do not depend on pixel positions.
    auto point = [&](int id, int arg, float& x, float& y) {
        frame(L"");
        for (const Hot& h : hots_)
            if (h.id == id && h.arg == arg) {
                x = h.r.x + h.r.w / 2;
                y = h.r.y + h.r.h / 2;
                return true;
            }
        return false;
    };

    while (std::getline(in, line)) {
        std::istringstream s(line);
        std::string cmd;
        s >> cmd;
        if (cmd.empty() || cmd[0] == '#') continue;
        if (cmd == "scan") {
            std::string p;
            std::getline(s >> std::ws, p);
            startScan(fromUtf8(p));
        } else if (cmd == "wait") {  // for scans and jobs
            const u64 limit = GetTickCount64() + 300000;
            for (;;) {
                pump(30);
                bool busy = *jobsRunning_ > 0;
                for (auto& e : scans_) busy |= e.scan->running();
                if (!busy || GetTickCount64() > limit) break;
            }
            pump(60);
            frame(L"");  // asks for the treemap at the right size
            while (*jobsRunning_ > 0) pump(10);
            pump(30);
        } else if (cmd == "pump") {
            int ms = 0;
            s >> ms;
            pump(ms);
        } else if (cmd == "size") {
            s >> W >> H;
        } else if (cmd == "theme") {
            s >> set_.theme;
            applyTheme();
            mapStale_ = true;
        } else if (cmd == "view") {
            int v = 0;
            s >> v;
            setView(static_cast<View>(v));
        } else if (cmd == "click" || cmd == "dbl" || cmd == "hover" || cmd == "right") {
            int id = 0, arg = 0;
            s >> id >> arg;
            float x = 0, y = 0;
            if (!point(id, arg, x, y)) {
                log << "NOT FOUND: " << line << "\n";
                continue;
            }
            onMouseMove(x, y);
            if (cmd != "hover") onButton(x, y, cmd == "dbl", cmd == "right");
            if (cmd == "dbl") log << "dbl ok\n";
        } else if (cmd == "at" || cmd == "hoverat") {
            float x = 0, y = 0;
            s >> x >> y;
            frame(L"");
            onMouseMove(x, y);
            hoverSince_ = 0;
            if (cmd == "at") onButton(x, y, false, false);
        } else if (cmd == "key") {
            int k = 0, n = 1;
            s >> k >> n;
            for (int i = 0; i < std::max(n, 1); ++i) onKey(static_cast<WPARAM>(k));
        } else if (cmd == "search") {
            std::string p;
            std::getline(s >> std::ws, p);
            SetWindowTextW(edit_, fromUtf8(p).c_str());
            runSearch();
        } else if (cmd == "compare") {
            std::string p;
            std::getline(s >> std::ws, p);
            std::wstring err;
            if (std::shared_ptr<Scan> old = loadSnapshot(normalizeRoot(fromUtf8(p)), err)) {
                compare_ = std::make_shared<Comparison>(current()->scan, old);
                compareScan_ = sel_.scan;
                rebuildTree();
            }
        } else if (cmd == "allow-delete") {
            std::string p;
            std::getline(s >> std::ws, p);
            deleteOnlyIn_ = normalizeRoot(fromUtf8(p)) + L"\\";
        } else if (cmd == "refresh") {  // the selected branch only
            refreshItem(sel_);
        } else if (cmd == "demo") {
            for (int i = 11; i >= 0; --i) {  // a year of history
                const auto past = demoScan(1.0 - i * 0.035 + (i % 3) * 0.02);
                past->finishedAt = unixNow() - static_cast<u32>(i) * 30 * 86400;
                appendHistory(dataDir_ + L"\\history.tsv", *past);
            }
            VolumeInfo d;
            d.root = L"D:\\";
            d.label = L"Example";
            d.fileSystem = L"NTFS";
            d.total = 500ull << 30;
            d.free = 165ull << 30;
            d.ready = true;
            drives_ = {d};
            Entry e{nextId_++, demoScan(1.0)};
            e.scan->volume = d;
            open_.insert(static_cast<u64>(e.id) << 34);
            sel_ = {};
            const int id = e.id;
            scans_.push_back(std::move(e));
            rebuildTree();
            select({id, 0}, false);
        } else if (cmd == "goto") {
            std::string p;
            std::getline(s >> std::ws, p);
            const u32 n = current()->scan->store().findPath(normalizeRoot(fromUtf8(p)));
            if (n != kNone) select({sel_.scan, n});
            else log << "NOT FOUND: " << line << "\n";
        } else if (cmd == "usage") {  // processor time while nothing happens, and memory
            int ms = 0;
            s >> ms;
            auto cpu = [] {
                FILETIME a, b, k, u;
                GetProcessTimes(GetCurrentProcess(), &a, &b, &k, &u);
                return ((static_cast<u64>(k.dwHighDateTime) << 32 | k.dwLowDateTime) + (static_cast<u64>(u.dwHighDateTime) << 32 | u.dwLowDateTime)) / 10000;
            };
            const u64 before = cpu();
            for (const u64 until = GetTickCount64() + static_cast<u64>(ms); GetTickCount64() < until;) {
                MsgWaitForMultipleObjects(0, nullptr, FALSE, 100, QS_ALLINPUT);
                pump(0);
            }
            PROCESS_MEMORY_COUNTERS_EX m{sizeof m};
            GetProcessMemoryInfo(GetCurrentProcess(), reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&m), sizeof m);
            log << "used " << cpu() - before << " ms of processor time in " << ms << " ms, memory " << (m.PrivateUsage >> 20) << " MB\n";
        } else if (cmd == "expand") {
            int n = 0;
            s >> n;
            expandTo(n);
        } else if (cmd == "pick") {
            int n = 0;
            s >> n;
            pickDuplicates(n);
        } else if (cmd == "state") {
            log << "sel=" << toUtf8(pathOf(sel_)) << " rows=" << rows_.size() << " lines=" << lines_.size() << " picked=" << picked_.size()
                << " view=" << static_cast<int>(view_) << " asked=" << toUtf8(lastQuestion_) << " toast=" << toUtf8(toast_) << "\n";
        } else if (cmd == "bench") {  // frames through the real, GPU-backed window target
            SetWindowPos(hwnd_, nullptr, 0, 0, static_cast<int>(W * scale_), static_cast<int>(H * scale_), SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            paintWindow();
            LARGE_INTEGER f, a, b;
            QueryPerformanceFrequency(&f);
            double worst = 0, sum = 0, cpu = 0;
            for (int i = 0; i < 200; ++i) {
                treeScroll_.jump(static_cast<float>(i) * 7);
                QueryPerformanceCounter(&a);
                target_->BeginDraw();
                const D2D1_SIZE_F z = target_->GetSize();
                paint(*window_, z.width, z.height);
                QueryPerformanceCounter(&b);
                cpu += 1000.0 * static_cast<double>(b.QuadPart - a.QuadPart) / static_cast<double>(f.QuadPart);
                target_->Flush();
                QueryPerformanceCounter(&b);
                target_->EndDraw();
                const double ms = 1000.0 * static_cast<double>(b.QuadPart - a.QuadPart) / static_cast<double>(f.QuadPart);
                worst = std::max(worst, ms);
                sum += ms;
            }
            treeScroll_.jump(0);
            log << "frame avg " << sum / 200 << " ms (painting " << cpu / 200 << "), worst " << worst << " ms\n";
        } else if (cmd == "shot") {
            std::string p;
            std::getline(s >> std::ws, p);
            frame(L"");
            pump(40);
            while (*jobsRunning_ > 0) pump(10);
            frame(fromUtf8(p));
        } else {
            log << "UNKNOWN " << cmd << "\n";
        }
        log.flush();
    }
    DestroyWindow(hwnd_);
    pump(20);
    return 0;
}

}  // namespace ui
#endif
