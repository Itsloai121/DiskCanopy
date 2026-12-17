#include "analysis.h"

#include <aclapi.h>
#include <bcrypt.h>
#include <sddl.h>

#include <queue>
#include <regex>
#include <thread>
#include <unordered_map>

#pragma comment(lib, "bcrypt.lib")
#pragma comment(lib, "advapi32.lib")

namespace dc {

const wchar_t* categoryName(Category c) {
    static const wchar_t* n[] = {L"Video", L"Images", L"Audio", L"Documents", L"Archives", L"Code", L"Programs", L"Other"};
    return n[static_cast<int>(c)];
}

Category categoryOf(std::wstring_view ext) {
    static const std::unordered_map<std::wstring, Category> map = [] {
        std::unordered_map<std::wstring, Category> m;
        auto put = [&](Category c, const wchar_t* list) {
            for (auto& e : splitList(list, L' ')) m.emplace(e, c);
        };
        put(Category::Video, L"mp4 mkv avi mov wmv flv webm m4v mpg mpeg m2ts vob 3gp ogv mts rmvb asf bik bk2");
        put(Category::Image, L"jpg jpeg png gif bmp tif tiff webp heic heif svg ico raw cr2 cr3 nef arw dng psd ai eps xcf "
                             L"dds tga hdr exr avif jxl kra clip");
        put(Category::Audio, L"mp3 wav flac aac ogg m4a wma opus aiff aif mid midi ape alac wem bnk fsb flp als");
        put(Category::Document, L"pdf doc docx xls xlsx ppt pptx odt ods odp rtf txt md epub mobi azw3 djvu csv tsv one tex "
                                L"pages numbers log vsdx accdb mdb pub xps pst ost eml msg");
        put(Category::Archive, L"zip rar 7z tar gz bz2 xz zst lz4 lzma cab iso img vhd vhdx vmdk vdi qcow2 wim esd tgz jar "
                               L"apk deb rpm pak dmg ova bak nupkg whl asar rpf arc");
        put(Category::Code, L"c h cpp hpp cc cxx cs java kt js mjs cjs ts tsx jsx py pyc pyi ipynb go rs rb php swift lua sh "
                            L"ps1 bat cmd html htm css scss less json xml yaml yml toml ini cfg conf sql vue svelte r m mm "
                            L"asm s dart lib obj o a pdb idb pch ilk map wasm");
        put(Category::Program, L"exe dll sys msi msix appx com scr drv ocx cpl mui efi so dylib winmd node bin dat pck uasset "
                               L"ucas utoc bundle assets mun cat manifest");
        return m;
    }();
    wchar_t buf[24];
    if (ext.empty() || ext.size() > 24) return Category::Other;
    for (size_t i = 0; i < ext.size(); ++i) buf[i] = lowerChar(ext[i]);
    auto it = map.find(std::wstring(buf, ext.size()));
    return it == map.end() ? Category::Other : it->second;
}

Category fileCategory(std::wstring_view n) { return categoryOf(extensionOf(n)); }

bool analyze(const Store& s, u32 dir, size_t topCount, Breakdown& out, const Cancel& cancel) {
    static const struct {
        const wchar_t* label;
        u32 days;
    } kAges[] = {{L"Today", 1},           {L"Past week", 7},          {L"Past month", 30},
                 {L"Past 3 months", 91},  {L"Past 6 months", 182},    {L"Past year", 365},
                 {L"1 – 2 years", 730}, {L"2 – 5 years", 1826}, {L"Over 5 years", 0}};
    out = {};
    for (auto& a : kAges) out.ages.push_back({a.label, {}});
    const u32 now = unixNow();

    // Keyed by a 64-bit hash of the lower-case extension; the text is stored once.
    std::unordered_map<u64, u32> index;
    index.reserve(4096);
    using Item = std::pair<u64, u32>;
    std::priority_queue<Item, std::vector<Item>, std::greater<>> top;
    u32 tick = 0;
    const bool ok = s.walk(dir, [&](u32 i) {
        if ((++tick & 0x3FFF) == 0 && cancel()) return false;
        if (s.isDir(i)) return true;
        const u64 size = s.size(i), alloc = s.alloc(i);
        const std::wstring_view ext = extensionOf(s.name(i));
        u64 h = 1469598103934665603ull;
        for (wchar_t c : ext) h = (h ^ lowerChar(c)) * 1099511628211ull;
        auto [it, fresh] = index.try_emplace(h, static_cast<u32>(out.types.size()));
        if (fresh) out.types.push_back({toLower(ext), categoryOf(ext), {}});
        TypeRow& row = out.types[it->second];
        row.t.add(size, alloc);
        out.categories[static_cast<int>(row.category)].add(size, alloc);
        out.all.add(size, alloc);

        const u32 m = s.mtime(i);
        const u32 days = m >= now ? 0 : (now - m) / 86400;
        size_t a = 0;
        while (a + 1 < std::size(kAges) && days >= kAges[a].days) ++a;
        out.ages[a].t.add(size, alloc);

        if (topCount) {
            if (top.size() < topCount) {
                top.push({size, i});
            } else if (size > top.top().first) {
                top.pop();
                top.push({size, i});
            }
        }
        return true;
    });
    if (!ok) return false;
    out.top.resize(top.size());
    for (size_t i = out.top.size(); i-- > 0; top.pop()) out.top[i] = top.top().second;
    std::sort(out.types.begin(), out.types.end(), [](const TypeRow& a, const TypeRow& b) { return a.t.size > b.t.size; });
    return true;
}

static std::wstring accountName(PSID sid) {
    wchar_t name[256], domain[256];
    DWORD n = 256, d = 256;
    SID_NAME_USE use;
    if (LookupAccountSidW(nullptr, sid, name, &n, domain, &d, &use))
        return *domain ? std::wstring(domain) + L"\\" + name : std::wstring(name);
    LPWSTR text = nullptr;
    std::wstring r = L"Unknown";
    if (ConvertSidToStringSidW(sid, &text)) {
        r = text;
        LocalFree(text);
    }
    return r;
}

bool analyzeOwners(const Store& s, u32 dir, std::vector<OwnerRow>& out, std::atomic<u64>* done, const Cancel& cancel) {
    std::vector<u32> files;
    u32 tick = 0;
    if (!s.walk(dir, [&](u32 i) {
            if (!s.isDir(i)) files.push_back(i);
            return (++tick & 0xFFFF) != 0 || !cancel();
        }))
        return false;
    const int threads = static_cast<int>(std::clamp(std::thread::hardware_concurrency(), 2u, 8u));
    std::vector<std::unordered_map<std::string, Totals>> parts(threads);
    std::atomic<size_t> next{0};
    std::atomic<bool> stop{false};
    std::vector<std::thread> pool;
    for (int t = 0; t < threads; ++t)
        pool.emplace_back([&, t] {
            std::vector<u8> sd(1024);
            while (!stop) {
                const size_t b = next.fetch_add(256);
                if (b >= files.size()) return;
                if (cancel()) {
                    stop = true;
                    return;
                }
                const size_t e = std::min(files.size(), b + 256);
                for (size_t k = b; k < e; ++k) {
                    const std::wstring p = longPath(s.path(files[k]));
                    DWORD need = 0;
                    BOOL ok = GetFileSecurityW(p.c_str(), OWNER_SECURITY_INFORMATION, sd.data(),
                                               static_cast<DWORD>(sd.size()), &need);
                    if (!ok && GetLastError() == ERROR_INSUFFICIENT_BUFFER) {
                        sd.resize(need);
                        ok = GetFileSecurityW(p.c_str(), OWNER_SECURITY_INFORMATION, sd.data(), need, &need);
                    }
                    PSID sid = nullptr;
                    BOOL def = FALSE;
                    std::string key;
                    if (ok && GetSecurityDescriptorOwner(sd.data(), &sid, &def) && sid && IsValidSid(sid))
                        key.assign(static_cast<const char*>(sid), GetLengthSid(sid));
                    parts[t][key].add(s.size(files[k]), s.alloc(files[k]));
                }
                if (done) done->fetch_add(e - b);
            }
        });
    for (auto& t : pool) t.join();
    if (stop) return false;
    std::unordered_map<std::string, Totals> all;
    for (auto& p : parts)
        for (auto& [k, v] : p) {
            Totals& t = all[k];
            t.size += v.size;
            t.alloc += v.alloc;
            t.files += v.files;
        }
    out.clear();
    for (auto& [k, v] : all)
        out.push_back({k.empty() ? L"(could not be read)" : accountName(const_cast<char*>(k.data())), v});
    std::sort(out.begin(), out.end(), [](const OwnerRow& a, const OwnerRow& b) { return a.t.size > b.t.size; });
    return true;
}

u64 parseSize(std::wstring_view s, bool& ok) {
    ok = false;
    const std::wstring t = toLower(s);
    wchar_t* end = nullptr;
    const double v = wcstod(t.c_str(), &end);
    if (end == t.c_str() || !(v >= 0)) return 0;
    while (*end == L' ') ++end;
    double mul = 1;
    const std::wstring u = end;
    if (u == L"k" || u == L"kb") mul = 1024.0;
    else if (u == L"m" || u == L"mb") mul = 1048576.0;
    else if (u == L"g" || u == L"gb") mul = 1073741824.0;
    else if (u == L"t" || u == L"tb") mul = 1099511627776.0;
    else if (!u.empty() && u != L"b") return 0;
    if (v * mul > 9e18) return 0;
    ok = true;
    return static_cast<u64>(v * mul);
}

u32 parseAge(std::wstring_view s, bool& ok) {
    ok = false;
    const std::wstring t = toLower(s);
    wchar_t* end = nullptr;
    const double v = wcstod(t.c_str(), &end);
    if (end == t.c_str() || !(v >= 0)) return 0;
    double unit = 86400;
    switch (*end) {
        case L'h': unit = 3600; break;
        case L'w': unit = 7 * 86400; break;
        case L'm': unit = 30.44 * 86400; break;
        case L'y': unit = 365.25 * 86400; break;
        case L'd':
        case 0: break;
        default: return 0;
    }
    ok = true;
    return static_cast<u32>(std::min(v * unit, 4e9));
}

Query parseQuery(std::wstring_view text, std::wstring& error) {
    Query q;
    error.clear();
    while (!text.empty() && text.front() == L' ') text.remove_prefix(1);
    while (!text.empty() && text.back() == L' ') text.remove_suffix(1);
    if (text.size() > 2 && text.front() == L'/' && text.back() == L'/') {
        q.regex = true;
        q.text = text.substr(1, text.size() - 2);
        return q;
    }
    const u32 now = unixNow();
    for (const std::wstring& word : splitList(text, L' ')) {
        const size_t colon = word.find(L':');
        const std::wstring key = colon == std::wstring::npos ? L"" : toLower(std::wstring_view(word).substr(0, colon));
        std::wstring val = colon == std::wstring::npos ? L"" : word.substr(colon + 1);
        bool ok = true;
        if (key == L"size") {
            const wchar_t op = val.empty() ? 0 : val[0];
            if (op == L'>' || op == L'<') val.erase(0, 1);
            const u64 v = parseSize(val, ok);
            (op == L'<' ? q.maxSize : q.minSize) = v;
        } else if (key == L"older" || key == L"newer") {
            const u32 age = parseAge(val, ok);
            const u32 at = age > now ? 0 : now - age;
            (key == L"older" ? q.changedBefore : q.changedAfter) = at;
        } else if (key == L"type") {
            const std::wstring v = toLower(val);
            if (v == L"file" || v == L"files") q.folders = false;
            else if (v == L"folder" || v == L"folders") q.files = false;
            else ok = false;
        } else if (key == L"ext") {
            for (auto& e : splitList(val, L',')) q.text += (q.text.empty() ? L"*." : L";*.") + e;
            q.folders = false;
        } else {
            if (!q.text.empty()) q.text += L' ';
            q.text += word;
        }
        if (!ok) error = L"Could not read “" + word + L"”. Try size:>100mb, older:1y or type:file.";
    }
    return q;
}

bool search(const Store& s, u32 dir, const Query& q, std::vector<u32>& out, std::wstring& error, const Cancel& cancel) {
    out.clear();
    error.clear();
    std::wregex re;
    if (q.regex) {
        try {
            re.assign(q.text, std::regex::icase | std::regex::optimize | std::regex::ECMAScript);
        } catch (const std::regex_error&) {
            error = L"That regular expression is not valid.";
            return true;
        }
    }
    struct Pattern {
        std::wstring text;
        bool wild;
    };
    std::vector<Pattern> patterns;
    if (!q.regex)
        for (auto& p : splitList(q.text)) patterns.push_back({toLower(p), p.find_first_of(L"*?") != std::wstring::npos});
    u32 tick = 0;
    const bool done = s.walk(dir, [&](u32 i) {
        if ((++tick & 0x1FFF) == 0 && cancel()) return false;
        if (i == dir) return true;
        const bool isDir = s.isDir(i);
        if (isDir ? !q.folders : !q.files) return true;
        const u64 size = s.size(i);
        if (size < q.minSize || size > q.maxSize) return true;
        const u32 m = s.mtime(i);
        if (m < q.changedAfter || m > q.changedBefore) return true;
        const std::wstring_view n = s.name(i);
        bool hit = true;
        if (q.regex) {
            try {
                hit = std::regex_search(n.begin(), n.end(), re);
            } catch (const std::regex_error&) {
                error = L"That regular expression is too complex.";
                return false;
            }
        } else if (!patterns.empty()) {
            hit = false;
            for (const auto& p : patterns)
                if (p.wild ? wildcardMatch(p.text, n) : containsNoCase(n, p.text)) {
                    hit = true;
                    break;
                }
        }
        if (hit) out.push_back(i);
        return true;
    });
    return done || !error.empty();
}

namespace {

struct Digest {
    u8 b[32];
    bool operator==(const Digest& o) const { return memcmp(b, o.b, 32) == 0; }
};
struct DigestHash {
    size_t operator()(const Digest& d) const {
        size_t h;
        memcpy(&h, d.b, sizeof h);
        return h;
    }
};

struct Hasher {
    BCRYPT_ALG_HANDLE alg = nullptr;
    Hasher() { BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, nullptr, 0); }
    ~Hasher() {
        if (alg) BCryptCloseAlgorithmProvider(alg, 0);
    }
    // Hashes up to `limit` bytes. Fails if the file cannot be read or its size changed since the scan.
    bool file(const std::wstring& path, u64 expected, u64 limit, std::vector<u8>& buf, Digest& out, const Cancel& cancel,
              std::atomic<u64>& bytes) const {
        UniqueHandle h(CreateFileW(longPath(path).c_str(), GENERIC_READ,
                                   FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING,
                                   FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_OPEN_NO_RECALL, nullptr));
        if (h.get() == INVALID_HANDLE_VALUE) return false;
        LARGE_INTEGER sz;
        if (!GetFileSizeEx(h.get(), &sz) || static_cast<u64>(sz.QuadPart) != expected) return false;
        BCRYPT_HASH_HANDLE hh = nullptr;
        if (BCryptCreateHash(alg, &hh, nullptr, 0, nullptr, 0, 0) < 0) return false;
        bool ok = true;
        u64 left = std::min(expected, limit);
        while (left) {
            if (cancel()) {
                ok = false;
                break;
            }
            DWORD got = 0;
            const DWORD want = static_cast<DWORD>(std::min<u64>(left, buf.size()));
            if (!ReadFile(h.get(), buf.data(), want, &got, nullptr) || got == 0) {
                ok = false;
                break;
            }
            BCryptHashData(hh, buf.data(), got, 0);
            bytes.fetch_add(got, std::memory_order_relaxed);
            left -= got;
        }
        if (ok) ok = BCryptFinishHash(hh, out.b, 32, 0) >= 0;
        BCryptDestroyHash(hh);
        return ok;
    }
};

}  // namespace

bool findDuplicates(const Store& s, u32 dir, u64 minSize, std::vector<DuplicateGroup>& out, DuplicateProgress& progress,
                    const Cancel& cancel) {
    out.clear();
    progress.stage = 1;
    std::vector<std::pair<u64, u32>> files;
    u32 tick = 0;
    if (!s.walk(dir, [&](u32 i) {
            if ((++tick & 0x3FFF) == 0 && cancel()) return false;
            const u16 f = s.flags(i);
            if (f & (kDir | kHardDup | kCloud | kLink)) return true;
            if (s.node(i).attrs & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)) return true;
            const u64 z = s.size(i);
            if (z >= std::max<u64>(minSize, 1)) files.push_back({z, i});
            return true;
        }))
        return false;
    std::sort(files.begin(), files.end(),
              [](const auto& a, const auto& b) { return a.first != b.first ? a.first > b.first : a.second < b.second; });

    std::vector<DuplicateGroup> groups;
    for (size_t i = 0; i < files.size();) {
        size_t j = i + 1;
        while (j < files.size() && files[j].first == files[i].first) ++j;
        if (j - i > 1) {
            DuplicateGroup g;
            g.size = files[i].first;
            for (size_t k = i; k < j; ++k) g.files.push_back(files[k].second);
            groups.push_back(std::move(g));
        }
        i = j;
    }

    // Two rounds: the first 64 KB weeds out almost everything, then whole files are compared.
    constexpr u64 kHead = 64 * 1024;
    const Hasher hasher;
    for (int round = 0; round < 2; ++round) {
        const u64 limit = round == 0 ? kHead : ~0ull;
        struct Job {
            u32 group, file;
        };
        std::vector<Job> jobs;
        u64 total = 0;
        for (u32 g = 0; g < groups.size(); ++g) {
            if (round == 1 && groups[g].size <= kHead) continue;  // already compared completely
            for (u32 f = 0; f < groups[g].files.size(); ++f) jobs.push_back({g, f});
            total += std::min(groups[g].size, limit) * groups[g].files.size();
        }
        progress.bytesDone = 0;
        progress.bytesTotal = total;
        progress.stage = 2 + round;
        std::vector<std::vector<Digest>> digests(groups.size());
        std::vector<std::vector<u8>> good(groups.size());
        for (u32 g = 0; g < groups.size(); ++g) {
            digests[g].resize(groups[g].files.size());
            good[g].assign(groups[g].files.size(), 0);
        }
        std::atomic<size_t> next{0};
        const int threads = static_cast<int>(std::clamp(std::thread::hardware_concurrency() / 2, 2u, 6u));
        std::vector<std::thread> pool;
        for (int t = 0; t < threads; ++t)
            pool.emplace_back([&] {
                // Below normal: hashing gigabytes must not make the rest of the PC feel slow.
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                std::vector<u8> buf(round == 0 ? size_t(kHead) : size_t(1) << 20);
                for (size_t k; (k = next.fetch_add(1)) < jobs.size() && !cancel();) {
                    const Job& j = jobs[k];
                    good[j.group][j.file] =
                        hasher.file(s.path(groups[j.group].files[j.file]), groups[j.group].size, limit, buf,
                                    digests[j.group][j.file], cancel, progress.bytesDone);
                }
            });
        for (auto& t : pool) t.join();
        if (cancel()) return false;

        std::vector<DuplicateGroup> settled;
        for (u32 g = 0; g < groups.size(); ++g) {
            if (round == 1 && groups[g].size <= kHead) {
                settled.push_back(std::move(groups[g]));
                continue;
            }
            std::unordered_map<Digest, std::vector<u32>, DigestHash> by;
            for (u32 f = 0; f < groups[g].files.size(); ++f)
                if (good[g][f]) by[digests[g][f]].push_back(groups[g].files[f]);
            for (auto& [d, list] : by)
                if (list.size() > 1) settled.push_back({groups[g].size, std::move(list)});
        }
        groups = std::move(settled);
    }
    std::sort(groups.begin(), groups.end(), [](const DuplicateGroup& a, const DuplicateGroup& b) {
        return a.wasted() != b.wasted() ? a.wasted() > b.wasted() : a.files[0] < b.files[0];
    });
    out = std::move(groups);
    return true;
}

}  // namespace dc
