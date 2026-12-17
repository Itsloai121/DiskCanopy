// Engine tests. They build their own folder tree in %TEMP% (or the folder given as the first argument)
// and remove it again. No test touches anything outside that folder.
#include "core/files.h"

#include <winioctl.h>

#include <cstdio>
#include <filesystem>
#include <fstream>
#include <map>

#include "core/mft.h"
#include "core/treemap.h"

using namespace dc;
namespace fs = std::filesystem;

static int g_checks = 0, g_failed = 0;
#define CHECK(x)                                                        \
    do {                                                                \
        ++g_checks;                                                     \
        if (!(x)) {                                                     \
            ++g_failed;                                                 \
            printf("  FAILED line %d: %s\n", __LINE__, #x);             \
        }                                                               \
    } while (0)

static const Cancel kNever = [] { return false; };

static void put(const fs::path& p, size_t n, char c = 'x') {
    fs::create_directories(longPath(p.parent_path().wstring()));
    std::ofstream f(longPath(p.wstring()), std::ios::binary);
    std::string s(std::min<size_t>(n, 1 << 20), c);
    for (size_t left = n; left;) {
        const size_t k = std::min(left, s.size());
        f.write(s.data(), static_cast<std::streamsize>(k));
        left -= k;
    }
}

static std::unique_ptr<Scan> scanOf(const fs::path& p, ScanOptions o = {}) {
    auto s = std::make_unique<Scan>(p.wstring(), o);
    s->start();
    s->wait();
    return s;
}

static void testText() {
    CHECK(formatSize(0) == L"0 B");
    CHECK(formatSize(1023) == L"1,023 B");
    CHECK(formatSize(1024) == L"1.0 KB");
    CHECK(formatSize(1048575) == L"1.0 MB");
    CHECK(formatSize(1536ull << 20) == L"1.5 GB");
    CHECK(formatSize(1536, Unit::Bytes) == L"1,536 B");
    CHECK(formatDelta(-2048) == L"\u22122.0 KB");
    CHECK(formatDelta(INT64_MIN).size() > 2);
    CHECK(formatCount(1234567) == L"1,234,567");
    CHECK(formatCount(100) == L"100");
    CHECK(wildcardMatch(L"*.TXT", L"readme.txt"));
    CHECK(!wildcardMatch(L"*.txt", L"readme.txt.bak"));
    CHECK(wildcardMatch(L"a*b?d", L"axxbcd"));
    CHECK(wildcardMatch(L"*", L""));
    CHECK(compareNoCase(L"file2", L"FILE10") < 0);
    CHECK(compareNoCase(L"abc", L"ABC") == 0);
    CHECK(extensionOf(L"a.tar.gz") == L"gz");
    CHECK(extensionOf(L".gitignore").empty());
    CHECK(extensionOf(L"name.").empty());
    CHECK(normalizeRoot(L"\"c:/\"") == L"C:\\");
    CHECK(normalizeRoot(L"c:") == L"C:\\");
    CHECK(normalizeRoot(L"C:\\Windows\\") == L"C:\\Windows");
    bool ok;
    CHECK(parseSize(L"1.5gb", ok) == 1610612736ull && ok);
    parseSize(L"12 parsecs", ok);
    CHECK(!ok);
    CHECK(parseAge(L"2d", ok) == 172800 && ok);
    std::wstring err;
    Query q = parseQuery(L"report size:>10mb older:1y type:file", err);
    CHECK(err.empty() && q.text == L"report" && q.minSize == 10485760 && !q.folders && q.files && q.changedBefore < unixNow());
    parseQuery(L"size:>big", err);
    CHECK(!err.empty());
}

static void testProtected() {
    const std::wstring win = L"C:\\Windows";
    const std::vector<std::wstring> f = {win, L"C:\\Program Files", L"C:\\Users", L"C:\\Users\\me", L"C:\\Users\\me\\AppData\\Local",
                                         L"C:\\Users\\me\\OneDrive\\Desktop", L""};
    for (const wchar_t* p : {L"C:\\", L"D:\\", L"C:\\windows", L"C:\\Windows\\System32", L"C:\\Windows\\WinSxS\\x", L"C:\\Windows\\Temp", L"c:\\users\\ME",
                             L"C:\\Users\\me\\AppData", L"C:\\Users\\me\\AppData\\Local", L"C:\\Users\\me\\OneDrive", L"C:\\Users\\me\\OneDrive\\Desktop"})
        CHECK(protectedPath(p, f, win));
    for (const wchar_t* p : {L"C:\\Windows.old", L"C:\\Windows\\Temp\\a.log", L"C:\\Users\\me\\Downloads", L"C:\\Users\\me\\AppData\\Local\\Temp",
                             L"C:\\Program Files\\App", L"C:\\Users\\mem", L"C:\\games", L"D:\\Windows"})
        CHECK(!protectedPath(p, f, win));
}

static void testScan(const fs::path& root) {
    put(root / L"a" / L"one.bin", 10000);
    put(root / L"a" / L"two.txt", 5);
    put(root / L"a" / L"deep" / L"three.mp4", 300000);
    put(root / L"b" / L"\u65E5\u672C\u8A9E \U0001F333.txt", 1234);
    put(root / L"empty.dat", 0);
    fs::create_directories(root / L"nothing here");
    // A path far beyond 260 characters.
    fs::path longDir = root / L"long";
    for (int i = 0; i < 8; ++i) longDir /= std::wstring(60, static_cast<wchar_t>(L'a' + i));
    put(longDir / L"end.bin", 777);

    auto s = scanOf(root);
    const Store& t = s->store();
    CHECK(s->state() == ScanState::Done);
    CHECK(t.files(0) == 6);
    CHECK(t.dirs(0) == 3 + 1 + 1 + 8);
    CHECK(t.size(0) == 10000 + 5 + 300000 + 1234 + 777);
    const u32 a = t.findPath((root / L"a").wstring());
    CHECK(a != kNone && t.size(a) == 310005 && t.files(a) == 3 && t.dirs(a) == 1);
    const u32 deepFile = t.findPath((longDir / L"end.bin").wstring());
    CHECK(deepFile != kNone && t.size(deepFile) == 777 && t.path(deepFile).size() > 400);
    CHECK(t.findPath((root / L"b" / L"\u65E5\u672C\u8A9E \U0001F333.txt").wstring()) != kNone);
    CHECK(t.findPath((root / L"zzz").wstring()) == kNone);

    // Refresh of one branch after a change on disk.
    put(root / L"a" / L"new.bin", 50000);
    s->refresh(a);
    s->wait();
    CHECK(t.size(t.findPath((root / L"a").wstring())) == 360005);
    CHECK(t.size(0) == 10000 + 5 + 300000 + 1234 + 777 + 50000 && t.files(0) == 7);

    // Removing an item updates every folder above it.
    Store& m = s->store();
    m.removeNode(m.findPath((root / L"a" / L"new.bin").wstring()));
    CHECK(t.size(0) == 312016 && t.files(0) == 6);
    CHECK(t.findPath((root / L"a" / L"new.bin").wstring()) == kNone);
    m.removeNode(m.findPath((root / L"a").wstring()));
    CHECK(t.size(0) == 2011 && t.files(0) == 3 && t.dirs(0) == 11);

    // Exclusions by name and by path.
    ScanOptions o;
    o.excludes = {L"*.mp4", (root / L"long").wstring()};
    auto e = scanOf(root, o);
    CHECK(e->store().findPath((root / L"a" / L"deep" / L"three.mp4").wstring()) == kNone);
    CHECK(e->store().findPath((root / L"long").wstring()) == kNone);
    CHECK(e->excluded == 2);

    auto missing = scanOf(root / L"does not exist");
    CHECK(missing->state() == ScanState::Failed && !missing->error().empty());

    Scan c(root.wstring(), {});
    c.start();
    c.cancel();
    c.wait();
    CHECK(c.state() == ScanState::Cancelled || c.state() == ScanState::Done);
}

static u64 diskSize(const fs::path& p) {
    DWORD hi = 0;
    const DWORD lo = GetCompressedFileSizeW(p.c_str(), &hi);
    return (static_cast<u64>(hi) << 32) | lo;
}

static void testDiskUsage(const fs::path& root) {
    put(root / L"plain.bin", 100000);
    fs::create_hard_link(root / L"plain.bin", root / L"other name.bin");
    {
        // 64 MB sparse file that holds only a little data.
        UniqueHandle h(CreateFileW((root / L"sparse.bin").c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, 0, nullptr));
        DWORD n;
        CHECK(DeviceIoControl(h.get(), FSCTL_SET_SPARSE, nullptr, 0, nullptr, 0, &n, nullptr));
        LARGE_INTEGER end;
        end.QuadPart = 64 << 20;
        SetFilePointerEx(h.get(), end, nullptr, FILE_BEGIN);
        SetEndOfFile(h.get());
        SetFilePointer(h.get(), 0, nullptr, FILE_BEGIN);
        WriteFile(h.get(), "hello", 5, &n, nullptr);
    }
    {
        put(root / L"squeezed.bin", 2 << 20);
        UniqueHandle h(CreateFileW((root / L"squeezed.bin").c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, 0, nullptr));
        USHORT f = COMPRESSION_FORMAT_DEFAULT;
        DWORD n;
        CHECK(DeviceIoControl(h.get(), FSCTL_SET_COMPRESSION, &f, sizeof f, nullptr, 0, &n, nullptr));
    }
    // A junction to the parent: following it would never end.
    const std::wstring cmd = L"cmd /c mklink /J \"" + (root / L"loop").wstring() + L"\" \"" + root.wstring() + L"\" >nul";
    _wsystem(cmd.c_str());

    auto s = scanOf(root);
    const Store& t = s->store();
    auto node = [&](const wchar_t* n) { return t.findChild(0, n); };
    CHECK(node(L"loop") != kNone && (t.flags(node(L"loop")) & kLink) && t.childCount(node(L"loop")) == 0);
    CHECK(t.size(node(L"sparse.bin")) == 64u << 20);
    CHECK(t.alloc(node(L"sparse.bin")) == diskSize(root / L"sparse.bin"));
    CHECK(t.alloc(node(L"squeezed.bin")) == diskSize(root / L"squeezed.bin"));
    CHECK(t.alloc(node(L"squeezed.bin")) < (2u << 20));
    CHECK(s->hardLinks == 1);
    CHECK(t.alloc(node(L"plain.bin")) + t.alloc(node(L"other name.bin")) == 102400);  // 25 clusters, once
    u64 sum = 0;
    t.forChildren(0, [&](u32 i) { sum += t.alloc(i); });
    CHECK(sum == t.alloc(0));
    RemoveDirectoryW((root / L"loop").c_str());
}

static void testAnalysis(const fs::path& root) {
    put(root / L"x" / L"film.MP4", 900000, 'f');
    put(root / L"x" / L"film copy.mp4", 900000, 'f');
    put(root / L"y" / L"almost.mp4", 899999, 'f');
    put(root / L"y" / L"same start.bin", 900000, 'f');
    {
        std::fstream f(root / L"y" / L"same start.bin", std::ios::in | std::ios::out | std::ios::binary);
        f.seekp(899999);
        f.put('!');  // identical except for the very last byte
    }
    put(root / L"y" / L"small1.txt", 20, 's');
    put(root / L"y" / L"small2.txt", 20, 's');
    auto s = scanOf(root);
    const Store& t = s->store();

    Breakdown b;
    CHECK(analyze(t, 0, 3, b, kNever));
    CHECK(b.all.files == 6 && b.all.size == t.size(0));
    CHECK(b.types[0].ext == L"mp4" && b.types[0].t.files == 3);
    CHECK(b.categories[static_cast<int>(Category::Video)].files == 3);
    CHECK(b.ages[0].t.files == 6);
    CHECK(b.top.size() == 3 && t.size(b.top[0]) == 900000);
    u64 sum = 0;
    for (auto& c : b.categories) sum += c.size;
    CHECK(sum == b.all.size);

    std::vector<DuplicateGroup> d;
    DuplicateProgress p;
    CHECK(findDuplicates(t, 0, 1, d, p, kNever));
    CHECK(d.size() == 2);
    CHECK(d.size() == 2 && d[0].size == 900000 && d[0].files.size() == 2 && d[0].wasted() == 900000);
    CHECK(findDuplicates(t, 0, 1000, d, p, kNever) && d.size() == 1);

    std::vector<u32> r;
    std::wstring err;
    auto count = [&](const wchar_t* q) {
        const Query parsed = parseQuery(q, err);
        search(t, 0, parsed, r, err, kNever);
        return r.size();
    };
    CHECK(count(L"film") == 2);
    CHECK(count(L"*.mp4") == 3);
    CHECK(count(L"ext:txt,bin") == 3);
    CHECK(count(L"/^small\\d/") == 2);
    CHECK(count(L"size:<1kb type:file") == 2);
    CHECK(count(L"type:folder") == 2);
    CHECK(count(L"older:1d") == 0);
    count(L"/([/");
    CHECK(!err.empty());

    std::vector<OwnerRow> ow;
    CHECK(analyzeOwners(t, 0, ow, nullptr, kNever));
    u64 files = 0;
    for (auto& o : ow) files += o.t.files;
    CHECK(files == 6 && !ow.empty());
}

static void testTreemap(const fs::path& root) {
    for (int i = 1; i <= 30; ++i) put(root / std::to_wstring(i % 5) / (std::to_wstring(i) + L".bin"), i * 5000ull);
    auto s = scanOf(root);
    TreemapStyle st;
    st.headerDepth = 0;
    for (auto& c : st.category) c = 0xFF808080;
    Treemap m;
    CHECK(buildTreemap(s->store(), 0, Metric::Size, 800, 600, st, m, kNever));
    double area = 0;
    for (auto& i : m.items) {
        CHECK(i.x >= -0.5f && i.y >= -0.5f && i.x + i.w <= 800.5f && i.y + i.h <= 600.5f);
        if (i.dir) continue;
        const double want = double(s->store().size(i.node)) / double(s->store().size(0)) * 480000;
        CHECK(std::abs(i.w * i.h - want) < want * 0.01 + 1);
        area += double(i.w) * i.h;
    }
    CHECK(std::abs(area - 480000) < 500);
    for (float y = 5; y < 600; y += 50)
        for (float x = 5; x < 800; x += 50) {
            const TreemapItem* h = m.hit(x, y);
            CHECK(h && !h->dir);
        }
}

static std::string slurp(const fs::path& p) {
    std::ifstream f(p, std::ios::binary);
    return {std::istreambuf_iterator<char>(f), {}};
}

static void testFiles(const fs::path& root) {
    put(root / L"d" / L"f1 & b.txt", 100);
    put(root / L"d" / L"=cmd, test.txt", 200);
    put(root / L"g.bin", 5000);
    auto s = scanOf(root / L"d" / L"..");
    std::wstring err;
    const fs::path out = root.parent_path() / L"out";
    fs::create_directories(out);

    CHECK(saveSnapshot(*s, (out / L"a.dcscan").wstring(), err));
    std::shared_ptr<Scan> back = loadSnapshot((out / L"a.dcscan").wstring(), err);
    CHECK(back && back->store().size(0) == s->store().size(0) && back->store().files(0) == 3);
    CHECK(back && back->store().findPath((root / L"g.bin").wstring()) != kNone && back->finishedAt == s->finishedAt);

    // Damaged files must be refused, never crash.
    const std::string good = slurp(out / L"a.dcscan");
    int refused = 0;
    for (size_t i = 0; i < 400; ++i) {
        std::string x = good;
        if (i % 4 == 0) x.resize(i * 7919 % good.size());
        else x[i * 104729 % good.size()] ^= static_cast<char>(1 + i % 255);
        std::ofstream(out / L"bad.dcscan", std::ios::binary) << x;
        std::wstring e;
        if (!loadSnapshot((out / L"bad.dcscan").wstring(), e)) ++refused;
    }
    CHECK(refused > 100);

    put(root / L"g.bin", 9000);
    put(root / L"brand new.bin", 10);
    std::shared_ptr<Scan> now = scanOf(root);
    Comparison cmp(now, back);
    CHECK(cmp.delta(0, Metric::Size) == 4010);
    CHECK(cmp.delta(now->store().findChild(0, L"g.bin"), Metric::Size) == 4000);
    CHECK(cmp.match(now->store().findChild(0, L"brand new.bin")) == kNone);
    CHECK(cmp.delta(now->store().findChild(0, L"d"), Metric::Size) == 0);

    ReportOptions o;
    o.files = true;
    for (auto [f, n] : std::map<ReportFormat, const wchar_t*>{{ReportFormat::Csv, L"r.csv"}, {ReportFormat::Html, L"r.html"},
                                                              {ReportFormat::Xml, L"r.xml"}, {ReportFormat::Text, L"r.txt"}}) {
        o.format = f;
        CHECK(reportFormatFor(n) == f);
        CHECK(exportTree(*now, 0, o, (out / n).wstring(), err));
        CHECK(slurp(out / n).find("g.bin") != std::string::npos);
    }
    CHECK(slurp(out / L"r.html").find("f1 &amp; b.txt") != std::string::npos);
    CHECK(slurp(out / L"r.csv").find("\"" + toUtf8(root.wstring()) + "\\d\\=cmd, test.txt\",200,") != std::string::npos);
    CHECK(!exportTree(*now, 0, o, (out / L"no such folder" / L"r.csv").wstring(), err) && !err.empty());

    const std::wstring hist = (out / L"history.tsv").wstring();
    appendHistory(hist, *back);
    appendHistory(hist, *now);
    const auto h = readHistory(hist, root.wstring());
    CHECK(h.size() == 2 && h[1].size == 9310);
    CHECK(readHistory(hist, L"Q:\\").empty());
}

// ---- A small NTFS volume built by hand ----------------------------------------------------------

namespace image {

constexpr u32 kCluster = 4096, kRec = 1024;

struct Attr {
    u32 type;
    std::string body;  // everything after the 16-byte common header
    u8 nonResident = 0, nameLen = 0;
    u16 nameOff = 0, flags = 0;
};

template <class T>
void poke(std::string& s, size_t at, T v) {
    if (s.size() < at + sizeof v) s.resize(at + sizeof v);
    memcpy(s.data() + at, &v, sizeof v);
}
constexpr u64 ft(u32 unixTime) { return (u64(unixTime) + 11644473600ull) * 10000000ull; }

Attr resident(u32 type, const std::string& value) {
    Attr a{type, {}};
    poke<u32>(a.body, 0, static_cast<u32>(value.size()));
    poke<u16>(a.body, 4, 24);
    poke<u16>(a.body, 6, 0);
    a.body += value;
    return a;
}
Attr standard(u32 mtime, u32 attrs) {
    std::string v;
    poke<u64>(v, 0, ft(mtime - 10));
    poke<u64>(v, 8, ft(mtime));
    poke<u64>(v, 16, ft(mtime));
    poke<u64>(v, 24, ft(mtime + 10));
    poke<u32>(v, 32, attrs);
    v.resize(72);
    return resident(0x10, v);
}
Attr fileName(u64 parent, const std::wstring& n, u8 space = 1) {
    std::string v;
    poke<u64>(v, 0, parent | (1ull << 48));
    v.resize(0x40);
    v += static_cast<char>(n.size());
    v += static_cast<char>(space);
    v.append(reinterpret_cast<const char*>(n.data()), n.size() * 2);
    return resident(0x30, v);
}
Attr bigData(u64 size, u64 alloc, const std::string& runs, u16 flags = 0, u64 total = 0, u64 startVcn = 0, const std::wstring& stream = L"") {
    Attr a{0x80, {}, 1};
    a.flags = flags;
    const u16 head = flags ? 0x48 : 0x40;
    a.nameLen = static_cast<u8>(stream.size());
    a.nameOff = head;
    const u16 runOff = static_cast<u16>(head + stream.size() * 2);
    poke<u64>(a.body, 0, startVcn);
    poke<u64>(a.body, 8, startVcn + alloc / kCluster - 1);
    poke<u16>(a.body, 16, runOff);
    poke<u64>(a.body, 0x18, alloc);
    poke<u64>(a.body, 0x20, size);
    poke<u64>(a.body, 0x28, size);
    if (flags) poke<u64>(a.body, 0x30, total);
    a.body.append(reinterpret_cast<const char*>(stream.data()), stream.size() * 2);
    a.body += runs + std::string(1, '\0');
    return a;
}

std::string record(u16 flags, const std::vector<Attr>& attrs, u64 base = 0) {
    std::string r(kRec, '\0');
    memcpy(r.data(), "FILE", 4);
    poke<u16>(r, 4, 0x30);
    poke<u16>(r, 6, 3);
    poke<u16>(r, 0x10, 1);
    poke<u16>(r, 0x14, 0x38);
    poke<u16>(r, 0x16, flags);
    poke<u64>(r, 0x20, base);
    size_t at = 0x38;
    for (const Attr& a : attrs) {
        const u32 len = static_cast<u32>((16 + a.body.size() + 7) & ~7ull);
        poke<u32>(r, at, a.type);
        poke<u32>(r, at + 4, len);
        r[at + 8] = static_cast<char>(a.nonResident);
        r[at + 9] = static_cast<char>(a.nameLen);
        poke<u16>(r, at + 10, a.nameOff);
        poke<u16>(r, at + 12, a.flags);
        memcpy(r.data() + at + 16, a.body.data(), a.body.size());
        at += len;
    }
    poke<u32>(r, at, 0xFFFFFFFF);
    poke<u32>(r, 0x18, static_cast<u32>(at + 8));
    const u16 tag = 0x5A5A;  // update sequence: protects each 512-byte sector
    poke<u16>(r, 0x30, tag);
    for (int s = 1; s <= 2; ++s) {
        memcpy(r.data() + 0x30 + s * 2, r.data() + s * 512 - 2, 2);
        memcpy(r.data() + s * 512 - 2, &tag, 2);
    }
    return r;
}

struct Source : BlockSource {
    std::string data;
    bool read(u64 off, void* b, u32 n) override {
        if (off + n > data.size()) return false;
        memcpy(b, data.data() + off, n);
        return true;
    }
};

}  // namespace image

static void testMft() {
    using namespace image;
    constexpr u16 used = 1, dir = 3;
    std::map<u32, std::string> rec;
    // The table itself lies in two pieces: clusters 4..9 and, further along, 20..25 (12 clusters = 48 records).
    const std::string mftRuns = {0x11, 6, 4, 0x11, 6, 16};
    rec[0] = record(used, {standard(1000, 6), fileName(5, L"$MFT", 3), bigData(48 * kRec, 48 * kRec, mftRuns)});
    rec[5] = record(dir, {standard(1000, 6), fileName(5, L".", 3)});
    rec[16] = record(dir, {standard(2000, 0), fileName(5, L"Music")});
    rec[17] = record(used, {standard(3000, 32), fileName(16, L"SONG~1.FLA", 2), fileName(16, L"song one.flac"),
                            bigData(1000000, 1003520, {0x21, 0x10, 0, 1})});
    rec[18] = record(used, {standard(4000, 32), fileName(16, L"tiny.txt"), resident(0x80, "hello")});
    rec[19] = record(used, {standard(5000, 0x220), fileName(5, L"sparse.bin"), bigData(1 << 30, 1 << 30, {0x02, 0, 4}, 0x8000, 65536)});
    // Two names, one file. The second name and the size sit in an extension record.
    rec[30] = record(used, {standard(6000, 32), fileName(5, L"linked.bin")});
    rec[31] = record(used, {fileName(16, L"linked again.bin"), bigData(50000, 53248, {0x11, 13, 60})}, 30 | (1ull << 48));
    // A later piece of the same data must not be counted twice.
    rec[32] = record(used, {bigData(0, 53248, {0x11, 13, 60}, 0, 0, 13)}, 30 | (1ull << 48));
    rec[33] = record(0, {standard(7000, 32), fileName(5, L"deleted.txt"), resident(0x80, "gone")});
    rec[34] = record(used, {standard(7000, 32), fileName(40, L"orphan.txt"), resident(0x80, "lost")});
    rec[35] = record(used, {standard(8000, 32), fileName(5, L"streams.exe"), bigData(8000, 0, {}, 0x8000, 0),
                            bigData(3000, 4096, {0x11, 1, 60}, 0, 0, 0, L"WofCompressedData")});
    rec[36] = record(dir, {standard(9000, 0), fileName(16, L"inner")});
    rec[37] = record(used, {standard(9999, 32), fileName(36, L"deep.txt"), resident(0x80, "1234567")});
    rec[47] = record(used, {standard(100, 32), fileName(5, L"last.txt"), resident(0x80, "abc")});

    Source src;
    src.data.resize(64 * kCluster);
    poke<u16>(src.data, 0x0B, 512);
    memcpy(&src.data[3], "NTFS    ", 8);
    src.data[0x0D] = 8;
    poke<u64>(src.data, 0x30, 4);
    src.data[0x40] = static_cast<char>(-10);
    for (auto& [n, r] : rec) {
        const u64 vcn = n / 4, lcn = vcn < 6 ? 4 + vcn : 20 + vcn - 6;
        memcpy(&src.data[lcn * kCluster + (n % 4) * kRec], r.data(), kRec);
    }

    auto parse = [&](Store& s, MftResult& r, std::wstring& e) {
        const u32 root = s.allocNodes(1);
        s.node(root).parent = kNone;
        s.node(root).flags = kDir;
        s.node(root).nameLen = 3;
        s.node(root).name = s.allocNames(3);
        memcpy(s.nameAt(s.node(root).name), L"X:\\", 6);
        return parseMft(src, s, nullptr, nullptr, nullptr, r, e, 2);
    };
    Store s;
    MftResult res;
    std::wstring err;
    CHECK(parse(s, res, err));
    auto at = [&](const wchar_t* p) { return s.findPath(p); };
    CHECK(at(L"X:\\Music\\song one.flac") != kNone);
    CHECK(s.size(at(L"X:\\Music\\song one.flac")) == 1000000 && s.alloc(at(L"X:\\Music\\song one.flac")) == 1003520);
    CHECK(s.mtime(at(L"X:\\Music\\song one.flac")) == 3000 && s.node(at(L"X:\\Music\\song one.flac")).atime == 3010);
    CHECK(at(L"X:\\Music\\SONG~1.FLA") == kNone);
    CHECK(s.size(at(L"X:\\Music\\tiny.txt")) == 5);
    CHECK(s.size(at(L"X:\\sparse.bin")) == 1u << 30 && s.alloc(at(L"X:\\sparse.bin")) == 65536);
    CHECK(at(L"X:\\linked.bin") != kNone && s.size(at(L"X:\\linked.bin")) == 50000 && s.alloc(at(L"X:\\linked.bin")) == 53248);
    CHECK(at(L"X:\\Music\\linked again.bin") != kNone);
    CHECK(res.hardLinks.size() == 2);
    CHECK(at(L"X:\\deleted.txt") == kNone && at(L"X:\\orphan.txt") == kNone);
    CHECK(s.size(at(L"X:\\streams.exe")) == 8000 && s.alloc(at(L"X:\\streams.exe")) == 4096);
    CHECK(s.size(at(L"X:\\Music\\inner\\deep.txt")) == 7);
    CHECK(s.size(at(L"X:\\last.txt")) == 3);
    const u32 music = at(L"X:\\Music");
    CHECK(s.files(music) == 4 && s.dirs(music) == 1 && s.size(music) == 1000000 + 5 + 50000 + 7 && s.mtime(music) == 9999);
    CHECK(s.files(0) == 9 && s.dirs(0) == 2);

    // Random damage must never crash the parser.
    const std::string good = src.data;
    u32 rnd = 12345;
    for (int i = 0; i < 3000; ++i) {
        src.data = good;
        for (int k = 0; k < 6; ++k) {
            rnd = rnd * 1664525 + 1013904223;
            src.data[(rnd >> 4) % src.data.size()] = static_cast<char>(rnd >> 24);
            // Aim at the records too, where the damage matters most.
            src.data[4 * kCluster + (rnd >> 3) % (6 * kCluster)] = static_cast<char>(rnd >> 16);
        }
        Store x;
        MftResult r;
        std::wstring e;
        parse(x, r, e);
    }
    CHECK(true);
}

int wmain(int argc, wchar_t** argv) {
    const fs::path base = (argc > 1 ? fs::path(argv[1]) : fs::temp_directory_path()) /
                          (L"DiskCanopyTests-" + std::to_wstring(GetCurrentProcessId()));
    struct {
        const char* name;
        std::function<void()> run;
    } tests[] = {{"text helpers", testText},
                 {"protected folders", testProtected},
                 {"folder scan", [&] { testScan(base / L"scan"); }},
                 {"disk usage, links, sparse, compressed", [&] { testDiskUsage(base / L"usage"); }},
                 {"types, ages, search, duplicates, owners", [&] { testAnalysis(base / L"analysis"); }},
                 {"treemap", [&] { testTreemap(base / L"map"); }},
                 {"snapshots, reports, history", [&] { testFiles(base / L"files"); }},
                 {"NTFS file table", testMft}};
    for (auto& t : tests) {
        const int before = g_failed;
        try {
            t.run();
        } catch (const std::exception& e) {
            ++g_failed;
            printf("  EXCEPTION %s\n", e.what());
        }
        printf("%s  %s\n", g_failed == before ? "ok    " : "FAILED", t.name);
    }
    std::error_code ec;
    fs::remove_all(longPath(base.wstring()), ec);
    printf("%d checks, %d failed\n", g_checks, g_failed);
    return g_failed ? 1 : 0;
}
