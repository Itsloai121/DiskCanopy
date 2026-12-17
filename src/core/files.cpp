#include "files.h"

#include <compressapi.h>

#pragma comment(lib, "cabinet.lib")

namespace dc {

namespace {

std::wstring lastError(const wchar_t* what, const std::wstring& path) {
    const DWORD e = GetLastError();
    wchar_t* msg = nullptr;
    FormatMessageW(FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, nullptr, e, 0,
                   reinterpret_cast<LPWSTR>(&msg), 0, nullptr);
    std::wstring r = std::wstring(what) + L" " + path + L".";
    if (msg) {
        r += L" ";
        r += msg;
        LocalFree(msg);
        while (!r.empty() && (r.back() == L'\n' || r.back() == L'\r' || r.back() == L' ')) r.pop_back();
    }
    return r;
}

// Writes to a temporary file first, so a failed export never leaves half a file behind.
class Writer {
public:
    explicit Writer(std::wstring path) : path_(std::move(path)), tmp_(path_ + L".part") {
        h_.reset(CreateFileW(longPath(tmp_).c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr));
        ok_ = h_.get() != INVALID_HANDLE_VALUE;
        if (!ok_) {
            error = lastError(L"Could not write", path_);
            h_.release();
        }
        buf_.reserve(kFlush + 4096);
    }
    ~Writer() {
        if (!done_ && h_) {
            h_.reset();
            DeleteFileW(longPath(tmp_).c_str());
        }
    }
    void put(std::string_view s) {
        buf_.append(s);
        if (buf_.size() >= kFlush) flush();
    }
    void put(const char* s) { put(std::string_view(s)); }
    void put(const std::string& s) { put(std::string_view(s)); }
    void put(const std::wstring& s) { put(toUtf8(s)); }
    bool ok() const { return ok_; }
    bool commit() {
        flush();
        if (!ok_) return false;
        h_.reset();
        done_ = true;
        if (MoveFileExW(longPath(tmp_).c_str(), longPath(path_).c_str(), MOVEFILE_REPLACE_EXISTING)) return true;
        error = lastError(L"Could not write", path_);
        DeleteFileW(longPath(tmp_).c_str());
        return false;
    }
    std::wstring error;

private:
    static constexpr size_t kFlush = 1 << 20;
    void flush() {
        size_t at = 0;
        while (ok_ && at < buf_.size()) {
            DWORD n = 0;
            const DWORD want = static_cast<DWORD>(std::min<size_t>(buf_.size() - at, 64u << 20));
            if (!WriteFile(h_.get(), buf_.data() + at, want, &n, nullptr)) {
                error = lastError(L"Could not write", path_);
                ok_ = false;
            }
            at += n;
        }
        buf_.clear();
    }
    std::wstring path_, tmp_;
    UniqueHandle h_;
    std::string buf_;
    bool ok_ = false, done_ = false;
};

std::string csvField(std::wstring_view v) {
    std::string s = toUtf8(v);
    // A leading formula character would be executed by a spreadsheet, so such names are marked as text.
    if (!s.empty() && (s[0] == '=' || s[0] == '+' || s[0] == '@')) s.insert(s.begin(), '\'');
    if (s.find_first_of(",\"\r\n;") == std::string::npos) return s;
    std::string r = "\"";
    for (char c : s) {
        if (c == '"') r += '"';
        r += c;
    }
    return r + "\"";
}

std::string markup(std::wstring_view v) {
    const std::string s = toUtf8(v);
    std::string r;
    r.reserve(s.size());
    for (char c : s) {
        switch (c) {
            case '&': r += "&amp;"; break;
            case '<': r += "&lt;"; break;
            case '>': r += "&gt;"; break;
            case '"': r += "&quot;"; break;
            default:
                if (static_cast<u8>(c) >= 0x20 || c == '\t') r += c;
        }
    }
    return r;
}

const char* kHtmlHead =
    "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>DiskCanopy report</title><style>"
    ":root{color-scheme:light dark}"
    "body{font:14px/1.45 'Segoe UI',system-ui,sans-serif;margin:32px auto;max-width:1100px;padding:0 20px}"
    "h1{font-size:22px;margin:0 0 4px}p{opacity:.7;margin:0 0 20px}table{border-collapse:collapse;width:100%}"
    "th,td{padding:5px 10px;text-align:right;border-bottom:1px solid #8883;white-space:nowrap}"
    "th:first-child,td:first-child{text-align:left;white-space:normal;word-break:break-word}"
    "th{position:sticky;top:0;background:Canvas}"
    "td.b{background-repeat:no-repeat;background-image:linear-gradient(#2f9e7a40,#2f9e7a40)}"
    "@media print{body{margin:0;max-width:none}th{position:static}}</style></head><body>";

}  // namespace

ReportFormat reportFormatFor(std::wstring_view path) {
    const std::wstring e = toLower(extensionOf(path.substr(path.find_last_of(L"\\/") + 1)));
    if (e == L"html" || e == L"htm") return ReportFormat::Html;
    if (e == L"xml") return ReportFormat::Xml;
    if (e == L"txt") return ReportFormat::Text;
    return ReportFormat::Csv;
}

bool exportTree(const Scan& scan, u32 top, const ReportOptions& o, const std::wstring& file, std::wstring& error) {
    const Store& s = scan.store();
    Writer w(file);
    const std::wstring topPath = s.path(top);
    const u64 total = std::max<u64>(s.size(top), 1);
    const std::wstring summary = formatSize(s.size(top), o.unit) + L" in " + formatCount(s.files(top)) + L" files and " +
                                 formatCount(s.dirs(top)) + L" folders, scanned " + formatDate(scan.finishedAt);
    switch (o.format) {
        case ReportFormat::Csv:
            w.put("\xEF\xBB\xBF");
            w.put("Path,Size (bytes),Allocated (bytes),Files,Folders,% of parent,Last modified,Type\r\n");
            break;
        case ReportFormat::Text: w.put(topPath + L"\r\n" + summary + L"\r\n\r\n"); break;
        case ReportFormat::Html:
            w.put(kHtmlHead);
            w.put("<h1>" + markup(topPath) + "</h1><p>" + markup(summary) +
                  "</p><table><tr><th>Name</th><th>Size</th><th>Allocated</th><th>Files</th><th>Folders</th>"
                  "<th>% of parent</th><th>Last modified</th></tr>\n");
            break;
        case ReportFormat::Xml:
            w.put("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<scan path=\"" + markup(topPath) + "\" date=\"" +
                  markup(formatDate(scan.finishedAt)) + "\">\n");
            break;
    }

    struct Item {
        u32 node;
        int depth;
        bool close;
    };
    std::vector<Item> stack{{top, 0, false}};
    std::vector<u32> kids;
    while (!stack.empty() && w.ok()) {
        const Item it = stack.back();
        stack.pop_back();
        const size_t indent = static_cast<size_t>(it.depth) * 2;
        if (it.close) {
            w.put(std::string(indent + 2, ' ') + "</folder>\n");
            continue;
        }
        const u32 i = it.node;
        const bool dir = s.isDir(i);
        const u32 parent = s.node(i).parent;
        const double pct = i == top || parent == kNone
                               ? 1.0
                               : static_cast<double>(s.size(i)) / static_cast<double>(std::max<u64>(s.size(parent), 1));
        const std::wstring name = i == top ? topPath : std::wstring(s.name(i));
        kids.clear();
        if (dir && (o.maxDepth < 0 || it.depth < o.maxDepth))
            s.forChildren(i, [&](u32 c) {
                if (o.files || s.isDir(c)) kids.push_back(c);
            });
        std::sort(kids.begin(), kids.end(),
                  [&](u32 a, u32 b) { return s.size(a) != s.size(b) ? s.size(a) < s.size(b) : a > b; });

        switch (o.format) {
            case ReportFormat::Csv: {
                char pc[32];
                snprintf(pc, sizeof pc, "%.2f", pct * 100);
                w.put(csvField(s.path(i)) + "," + std::to_string(s.size(i)) + "," + std::to_string(s.alloc(i)) + "," +
                      std::to_string(dir ? s.files(i) : 1) + "," + std::to_string(s.dirs(i)) + "," + pc + "," +
                      toUtf8(formatDate(s.mtime(i))) + (dir ? ",Folder\r\n" : ",File\r\n"));
                break;
            }
            case ReportFormat::Text: {
                std::wstring size = formatSize(s.size(i), o.unit);
                if (size.size() < 12) size.insert(0, 12 - size.size(), L' ');
                w.put(size + L"  " + std::wstring(indent, L' ') + name + (dir && i != top ? L"\\" : L"") + L"\r\n");
                break;
            }
            case ReportFormat::Html: {
                char st[128];
                snprintf(st, sizeof st, "<tr><td class=\"b\" style=\"padding-left:%dpx;background-size:%.2f%% 100%%\">",
                         10 + it.depth * 18, 100.0 * static_cast<double>(s.size(i)) / static_cast<double>(total));
                w.put(st + markup(name) + "</td><td>" + markup(formatSize(s.size(i), o.unit)) + "</td><td>" +
                      markup(formatSize(s.alloc(i), o.unit)) + "</td><td>" + (dir ? markup(formatCount(s.files(i))) : "") +
                      "</td><td>" + (dir ? markup(formatCount(s.dirs(i))) : "") + "</td><td>" + markup(formatPercent(pct)) +
                      "</td><td>" + markup(formatDate(s.mtime(i))) + "</td></tr>\n");
                break;
            }
            case ReportFormat::Xml: {
                std::string line(indent + 2, ' ');
                line += dir ? "<folder" : "<file";
                line += " name=\"" + markup(name) + "\" size=\"" + std::to_string(s.size(i)) + "\" allocated=\"" +
                        std::to_string(s.alloc(i)) + "\"";
                if (dir)
                    line += " files=\"" + std::to_string(s.files(i)) + "\" folders=\"" + std::to_string(s.dirs(i)) + "\"";
                line += " modified=\"" + toUtf8(formatDate(s.mtime(i))) + "\"";
                line += kids.empty() ? "/>\n" : ">\n";
                w.put(line);
                if (!kids.empty()) stack.push_back({i, it.depth, true});
                break;
            }
        }
        for (u32 c : kids) stack.push_back({c, it.depth + 1, false});
    }
    if (o.format == ReportFormat::Html) w.put("</table></body></html>\n");
    if (o.format == ReportFormat::Xml) w.put("</scan>\n");
    if (w.commit()) return true;
    error = w.error;
    return false;
}

std::wstring tableToText(const TableData& t) {
    std::wstring r;
    auto line = [&](const std::vector<std::wstring>& cells) {
        for (size_t i = 0; i < cells.size(); ++i) {
            if (i) r += L'\t';
            r += cells[i];
        }
        r += L"\r\n";
    };
    line(t.header);
    for (auto& row : t.rows) line(row);
    return r;
}

bool exportTable(const TableData& t, ReportFormat f, const std::wstring& file, std::wstring& error) {
    Writer w(file);
    if (f == ReportFormat::Text) {
        w.put(tableToText(t));
    } else if (f == ReportFormat::Csv) {
        w.put("\xEF\xBB\xBF");
        auto line = [&](const std::vector<std::wstring>& cells) {
            for (size_t i = 0; i < cells.size(); ++i) w.put((i ? "," : "") + csvField(cells[i]));
            w.put("\r\n");
        };
        line(t.header);
        for (auto& r : t.rows) line(r);
    } else if (f == ReportFormat::Html) {
        w.put(kHtmlHead);
        w.put("<h1>" + markup(t.title) + "</h1><table><tr>");
        for (auto& h : t.header) w.put("<th>" + markup(h) + "</th>");
        w.put("</tr>\n");
        for (auto& r : t.rows) {
            w.put("<tr>");
            for (auto& c : r) w.put("<td>" + markup(c) + "</td>");
            w.put("</tr>\n");
        }
        w.put("</table></body></html>\n");
    } else {
        w.put("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<table title=\"" + markup(t.title) + "\">\n");
        for (auto& r : t.rows) {
            w.put("  <row>");
            for (size_t i = 0; i < r.size() && i < t.header.size(); ++i)
                w.put("<cell column=\"" + markup(t.header[i]) + "\">" + markup(r[i]) + "</cell>");
            w.put("</row>\n");
        }
        w.put("</table>\n");
    }
    if (w.commit()) return true;
    error = w.error;
    return false;
}

// ---- Saved scans -------------------------------------------------------------------------------

namespace {
constexpr char kMagic[8] = {'D', 'C', 'S', 'C', 'A', 'N', '0', '1'};
constexpr u64 kBlock = 8ull << 20;

struct SnapHeader {
    char magic[8];
    u32 nodes, when;
    u64 nameChars;
    u64 denied, excluded, hardLinks;
    double seconds;
};
}  // namespace

bool saveSnapshot(const Scan& scan, const std::wstring& file, std::wstring& error) {
    const Store& s = scan.store();
    // Re-pack breadth-first: drops removed and replaced branches and keeps children contiguous.
    std::vector<Node> nodes;
    std::wstring names;
    std::vector<u32> from;
    nodes.reserve(s.count());
    from.reserve(s.count());
    auto add = [&](u32 src, u32 parent) {
        Node n = s.node(src);
        n.parent = parent;
        n.kids = 0;
        n.name = static_cast<u32>(names.size());
        names += s.name(src);
        nodes.push_back(n);
        from.push_back(src);
    };
    add(0, kNone);
    for (u32 i = 0; i < nodes.size(); ++i) {
        if (!(nodes[i].flags & kDir)) continue;
        const u32 first = static_cast<u32>(nodes.size());
        s.forChildren(from[i], [&](u32 c) { add(c, i); });
        const u64 n = nodes.size() - first;
        if (n) nodes[i].kids = (n << 32) | first;
    }

    SnapHeader h{};
    memcpy(h.magic, kMagic, 8);
    h.nodes = static_cast<u32>(nodes.size());
    h.when = scan.finishedAt;
    h.nameChars = names.size();
    h.denied = scan.denied;
    h.excluded = scan.excluded;
    h.hardLinks = scan.hardLinks;
    h.seconds = scan.seconds();

    COMPRESSOR_HANDLE c = nullptr;
    if (!CreateCompressor(COMPRESS_ALGORITHM_XPRESS_HUFF, nullptr, &c))
        return error = L"Windows compression is not available.", false;
    Writer w(file);
    w.put(std::string_view(reinterpret_cast<const char*>(&h), sizeof h));
    std::vector<char> buf(kBlock + kBlock / 4);
    auto blocks = [&](const void* data, u64 n) {
        const u8* p = static_cast<const u8*>(data);
        for (u64 at = 0; at < n; at += kBlock) {
            SIZE_T out = 0;
            if (!Compress(c, p + at, std::min(kBlock, n - at), buf.data(), buf.size(), &out)) return false;
            const u64 sz = out;
            w.put(std::string_view(reinterpret_cast<const char*>(&sz), 8));
            w.put(std::string_view(buf.data(), out));
        }
        return true;
    };
    const bool ok = blocks(nodes.data(), nodes.size() * sizeof(Node)) && blocks(names.data(), names.size() * sizeof(wchar_t));
    CloseCompressor(c);
    if (!ok) return error = L"Could not compress the scan.", false;
    if (w.commit()) return true;
    error = w.error;
    return false;
}

std::unique_ptr<Scan> loadSnapshot(const std::wstring& file, std::wstring& error) {
    const std::wstring bad = L"This is not a valid DiskCanopy scan file.";
    UniqueHandle f(CreateFileW(longPath(file).c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                               FILE_FLAG_SEQUENTIAL_SCAN, nullptr));
    if (f.get() == INVALID_HANDLE_VALUE) return error = lastError(L"Could not open", file), nullptr;
    LARGE_INTEGER fileSize{};
    GetFileSizeEx(f.get(), &fileSize);
    auto read = [&](void* p, u64 n) {
        DWORD got = 0;
        return n <= 0x7FFFFFFF && ReadFile(f.get(), p, static_cast<DWORD>(n), &got, nullptr) && got == n;
    };
    SnapHeader h;
    if (!read(&h, sizeof h) || memcmp(h.magic, kMagic, 8) != 0 || h.nodes == 0 || h.nodes > (1u << 28) ||
        h.nameChars > 0xFFFFFFFFull)
        return error = bad, nullptr;
    // A tiny file cannot really expand to gigabytes; refuse before allocating.
    if ((h.nodes * sizeof(Node) + h.nameChars * 2) / 2000 > static_cast<u64>(fileSize.QuadPart)) return error = bad, nullptr;

    DECOMPRESSOR_HANDLE d = nullptr;
    if (!CreateDecompressor(COMPRESS_ALGORITHM_XPRESS_HUFF, nullptr, &d))
        return error = L"Windows compression is not available.", nullptr;
    struct Guard {
        DECOMPRESSOR_HANDLE d;
        ~Guard() { CloseDecompressor(d); }
    } guard{d};
    std::vector<char> buf;
    auto blocks = [&](void* data, u64 n) {
        u8* p = static_cast<u8*>(data);
        for (u64 at = 0; at < n; at += kBlock) {
            const u64 len = std::min(kBlock, n - at);
            u64 sz = 0;
            if (!read(&sz, 8) || sz == 0 || sz > kBlock * 2) return false;
            buf.resize(sz);
            SIZE_T out = 0;
            if (!read(buf.data(), sz) || !Decompress(d, buf.data(), sz, p + at, len, &out) || out != len) return false;
        }
        return true;
    };
    try {
        std::vector<Node> nodes(h.nodes);
        std::wstring names(h.nameChars, L'\0');
        if (!blocks(nodes.data(), nodes.size() * sizeof(Node)) || !blocks(names.data(), names.size() * sizeof(wchar_t)))
            return error = bad, nullptr;
        // Never trust offsets that come from a file.
        for (u32 i = 0; i < h.nodes; ++i) {
            const Node& n = nodes[i];
            const u64 first = static_cast<u32>(n.kids), count = n.kids >> 32;
            if (static_cast<u64>(n.name) + n.nameLen > h.nameChars || (i == 0 ? n.parent != kNone : n.parent >= i) ||
                (count && (first <= i || first + count > h.nodes || !(n.flags & kDir))))
                return error = bad, nullptr;
            for (u64 k = first; k < first + count; ++k)
                if (nodes[k].parent != i) return error = bad, nullptr;
        }
        auto scan = std::make_unique<Scan>(names.substr(nodes[0].name, nodes[0].nameLen), ScanOptions{});
        Store& s = scan->store();
        if (h.nodes > 1) s.allocNodes(h.nodes - 1);
        const u32 base = s.allocNames(static_cast<u32>(names.size()));
        memcpy(s.nameAt(base), names.data(), names.size() * sizeof(wchar_t));
        for (Node& n : nodes) n.name += base;
        memcpy(&s.node(0), nodes.data(), nodes.size() * sizeof(Node));
        scan->denied = h.denied;
        scan->excluded = h.excluded;
        scan->hardLinks = h.hardLinks;
        scan->method = L"saved scan";
        scan->markLoaded(h.when, h.seconds);
        return scan;
    } catch (const std::bad_alloc&) {
        error = L"Not enough memory to open this scan.";
        return nullptr;
    }
}

Comparison::Comparison(std::shared_ptr<const Scan> now, std::shared_ptr<const Scan> before)
    : now_(std::move(now)), before_(std::move(before)) {}

u32 Comparison::match(u32 node) {
    const Store &a = now_->store(), &b = before_->store();
    if (node == 0) return 0;
    if (node >= map_.size()) map_.resize(std::max<size_t>(a.count(), static_cast<size_t>(node) + 1), 0);
    if (map_[node]) return map_[node] == 1 ? kNone : map_[node] - 2;
    const u32 p = match(a.node(node).parent);
    const u32 r = p == kNone ? kNone : b.findChild(p, a.name(node));
    map_[node] = r == kNone ? 1 : r + 2;
    return r;
}

i64 Comparison::delta(u32 node, Metric m) {
    const u32 old = match(node);
    const u64 a = metricOf(now_->store(), node, m), b = old == kNone ? 0 : metricOf(before_->store(), old, m);
    return static_cast<i64>(a) - static_cast<i64>(b);
}

// ---- History: one tab-separated line per finished scan -----------------------------------------

bool writeFile(const std::wstring& path, std::string_view data, std::wstring& error) {
    Writer w(path);
    w.put(data);
    if (w.commit()) return true;
    error = w.error;
    return false;
}

bool readFile(const std::wstring& path, std::string& data) {
    UniqueHandle h(CreateFileW(longPath(path).c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                               OPEN_EXISTING, 0, nullptr));
    LARGE_INTEGER sz;
    if (h.get() == INVALID_HANDLE_VALUE || !GetFileSizeEx(h.get(), &sz) || sz.QuadPart > (64 << 20)) return false;
    data.resize(static_cast<size_t>(sz.QuadPart));
    DWORD got = 0;
    if (!data.empty() && !ReadFile(h.get(), data.data(), static_cast<DWORD>(data.size()), &got, nullptr)) return false;
    data.resize(got);
    return true;
}

bool protectedPath(std::wstring_view path, const std::vector<std::wstring>& folders, std::wstring_view windows) {
    auto within = [](std::wstring_view p, std::wstring_view dir) {
        return p.size() > dir.size() && p[dir.size()] == L'\\' && equalsNoCase(p.substr(0, dir.size()), dir);
    };
    if (path.size() <= 3) return true;
    for (const auto& f : folders)
        if (!f.empty() && (equalsNoCase(f, path) || within(f, path))) return true;
    return within(path, windows) && !within(path, std::wstring(windows) + L"\\Temp");
}

void appendHistory(const std::wstring& file, const Scan& scan) {
    const Store& s = scan.store();
    const std::string line = std::to_string(scan.finishedAt) + "\t" + std::to_string(s.size(0)) + "\t" +
                             std::to_string(s.alloc(0)) + "\t" + std::to_string(s.files(0)) + "\t" + toUtf8(scan.root()) + "\n";
    UniqueHandle h(CreateFileW(longPath(file).c_str(), FILE_APPEND_DATA, FILE_SHARE_READ, nullptr, OPEN_ALWAYS,
                               FILE_ATTRIBUTE_NORMAL, nullptr));
    DWORD n = 0;
    if (h.get() != INVALID_HANDLE_VALUE) WriteFile(h.get(), line.data(), static_cast<DWORD>(line.size()), &n, nullptr);
}

std::vector<HistoryPoint> readHistory(const std::wstring& file, std::wstring_view root) {
    std::vector<HistoryPoint> out;
    std::string data;
    if (!readFile(file, data)) return out;
    for (const std::wstring& line : splitList(fromUtf8(data), L'\n')) {
        const auto f = splitList(line, L'\t');
        if (f.size() != 5 || !equalsNoCase(f[4], root)) continue;
        out.push_back({static_cast<u32>(wcstoul(f[0].c_str(), nullptr, 10)), wcstoull(f[1].c_str(), nullptr, 10),
                       wcstoull(f[2].c_str(), nullptr, 10), wcstoull(f[3].c_str(), nullptr, 10)});
    }
    std::sort(out.begin(), out.end(), [](const HistoryPoint& a, const HistoryPoint& b) { return a.when < b.when; });
    return out;
}

}  // namespace dc
