#include "mft.h"

#include <thread>

#include "scanner.h"

namespace dc {

namespace {

constexpr u64 kRefMask = 0x0000FFFFFFFFFFFFull;
constexpr u32 kRootRecord = 5;
constexpr u64 kChunk = 4ull << 20;

template <class T>
T rd(const u8* p) {
    T v;
    memcpy(&v, p, sizeof v);
    return v;
}

struct Run {
    u64 vcn, lcn, len;  // clusters; lcn == ~0 for holes
};

struct Rec {
    u64 size = 0, alloc = 0;
    u32 mtime = 0, atime = 0, ctime = 0, attrs = 0;
    u32 parent = kNone;
    u32 name = 0;
    u16 nameLen = 0;
    u8 state = 0;  // 1 = in use, 2 = directory, 4 = link reparse point
};
enum : u8 { kUsed = 1, kIsDir = 2, kIsLink = 4 };

struct ExtraName {
    u32 rec, parent, name;
    u16 nameLen;
};
struct Fix {  // data found in an extension record, owned by `rec`
    u32 rec;
    u64 size, alloc;
    bool link;
};

bool applyFixups(u8* r, u32 size) {
    if (memcmp(r, "FILE", 4) != 0) return false;
    const u32 off = rd<u16>(r + 4), count = rd<u16>(r + 6);
    if (count == 0 || off + count * 2u > size || (count - 1) * 512u > size) return false;
    const u16 tag = rd<u16>(r + off);
    for (u32 i = 1; i < count; ++i) {
        u8* tail = r + i * 512 - 2;
        if (rd<u16>(tail) != tag) return false;
        memcpy(tail, r + off + i * 2, 2);
    }
    return true;
}

// f(type, attribute, length) for every attribute that lies fully inside the record.
template <class F>
void forAttributes(const u8* r, u32 size, F&& f) {
    u32 at = rd<u16>(r + 0x14);
    const u32 end = std::min(size, rd<u32>(r + 0x18));
    while (at + 16 <= end) {
        const u32 type = rd<u32>(r + at);
        if (type == 0xFFFFFFFF) return;
        const u32 len = rd<u32>(r + at + 4);
        if (len < 24 || len > end - at) return;
        if (r[at + 8] && len < 0x40) return;
        f(type, r + at, len);
        at += len;
    }
}

bool residentValue(const u8* a, u32 len, const u8*& v, u32& n) {
    if (a[8]) return false;
    n = rd<u32>(a + 0x10);
    const u32 off = rd<u16>(a + 0x14);
    if (off > len || n > len - off) return false;
    v = a + off;
    return true;
}

bool decodeRuns(const u8* a, u32 len, std::vector<Run>& out) {
    u64 vcn = rd<u64>(a + 0x10);
    u32 p = rd<u16>(a + 0x20);
    i64 lcn = 0;
    while (p < len && a[p]) {
        const u32 nl = a[p] & 15, no = a[p] >> 4;
        ++p;
        if (nl == 0 || nl > 8 || no > 8 || p + nl + no > len) return false;
        u64 count = 0;
        for (u32 i = 0; i < nl; ++i) count |= static_cast<u64>(a[p + i]) << (8 * i);
        p += nl;
        if (no) {
            u64 d = 0;
            for (u32 i = 0; i < no; ++i) d |= static_cast<u64>(a[p + i]) << (8 * i);
            if (no < 8 && (a[p + no - 1] & 0x80)) d |= ~0ull << (8 * no);
            lcn += static_cast<i64>(d);
            if (lcn < 0) return false;
        }
        p += no;
        out.push_back({vcn, no ? static_cast<u64>(lcn) : ~0ull, count});
        vcn += count;
    }
    return true;
}

u64 allocatedSize(const u8* a, u32 len) {
    const u16 flags = rd<u16>(a + 0x0C);
    if ((flags & 0x80FF) && len >= 0x48) return rd<u64>(a + 0x40);  // compressed or sparse
    return rd<u64>(a + 0x28);
}

struct Table {
    BlockSource& src;
    u64 clusterSize = 0;
    u32 recordSize = 0;
    u64 bytes = 0;
    std::vector<Run> runs;

    bool read(u64 off, u8* buf, u64 n) const {
        while (n) {
            const u64 vcn = off / clusterSize;
            auto it = std::upper_bound(runs.begin(), runs.end(), vcn, [](u64 v, const Run& r) { return v < r.vcn; });
            if (it == runs.begin()) return false;
            --it;
            if (vcn >= it->vcn + it->len || it->lcn == ~0ull) return false;
            const u64 inRun = off - it->vcn * clusterSize;
            const u64 take = std::min(n, it->len * clusterSize - inRun);
            if (!src.read(it->lcn * clusterSize + inRun, buf, static_cast<u32>(take))) return false;
            off += take;
            buf += take;
            n -= take;
        }
        return true;
    }
};

bool openTable(BlockSource& src, Table& t, std::wstring& err) {
    std::vector<u8> boot(4096);
    if (!src.read(0, boot.data(), 4096)) return err = L"cannot read the boot sector", false;
    if (memcmp(&boot[3], "NTFS    ", 8) != 0) return err = L"not an NTFS volume", false;
    const u32 bps = rd<u16>(&boot[0x0B]);
    const u32 spcRaw = boot[0x0D];
    const u64 spc = spcRaw > 0x80 ? 1ull << (256 - spcRaw) : spcRaw;
    const auto cpr = static_cast<signed char>(boot[0x40]);
    if (bps < 256 || bps > 4096 || (bps & (bps - 1)) || spc == 0 || spc > (1u << 16) || cpr < -20 || cpr == 0)
        return err = L"unexpected boot sector", false;
    t.clusterSize = bps * spc;
    const u64 rs = cpr > 0 ? cpr * t.clusterSize : 1ull << -cpr;
    if (rs < 512 || rs > 65536 || (rs & (rs - 1))) return err = L"unexpected record size", false;
    t.recordSize = static_cast<u32>(rs);

    const u64 mftAt = rd<u64>(&boot[0x30]) * t.clusterSize;
    std::vector<u8> rec(std::max<u32>(t.recordSize, 4096));
    if (!src.read(mftAt, rec.data(), static_cast<u32>(rec.size())) || !applyFixups(rec.data(), t.recordSize))
        return err = L"cannot read the file table header", false;

    bool ok = true;
    std::vector<u8> list;       // $ATTRIBUTE_LIST, only present when the table is very fragmented
    std::vector<Run> listRuns;
    u64 listBytes = 0;
    forAttributes(rec.data(), t.recordSize, [&](u32 type, const u8* a, u32 len) {
        if (type == 0x80 && a[9] == 0 && a[8] && rd<u64>(a + 0x10) == 0) {
            t.bytes = rd<u64>(a + 0x30);
            ok = ok && decodeRuns(a, len, t.runs);
        } else if (type == 0x20) {
            const u8* v;
            u32 n;
            if (residentValue(a, len, v, n)) list.assign(v, v + n);
            else if (a[8]) {
                listBytes = rd<u64>(a + 0x30);
                ok = ok && decodeRuns(a, len, listRuns);
            }
        }
    });
    if (!ok || t.runs.empty() || t.bytes < t.recordSize) return err = L"cannot read the file table layout", false;

    if (!listRuns.empty() && listBytes && listBytes < (16u << 20)) {
        Table lt{src, t.clusterSize, t.recordSize, listBytes, listRuns};
        const u64 padded = (listBytes + t.clusterSize - 1) / t.clusterSize * t.clusterSize;
        list.resize(padded);
        if (!lt.read(0, list.data(), padded)) return err = L"cannot read the file table layout", false;
        list.resize(listBytes);
    }
    for (size_t p = 0; p + 26 <= list.size();) {
        const u32 type = rd<u32>(&list[p]);
        const u32 len = rd<u16>(&list[p + 4]);
        if (len < 26) break;
        if (type == 0x80 && list[p + 6] == 0 && rd<u64>(&list[p + 8]) != 0) {
            const u64 no = rd<u64>(&list[p + 16]) & kRefMask;
            std::vector<u8> ext(t.recordSize);
            if (!t.read(no * t.recordSize, ext.data(), t.recordSize) || !applyFixups(ext.data(), t.recordSize))
                return err = L"cannot read the file table layout", false;
            forAttributes(ext.data(), t.recordSize, [&](u32 ty, const u8* a, u32 l) {
                if (ty == 0x80 && a[9] == 0 && a[8]) ok = ok && decodeRuns(a, l, t.runs);
            });
            std::sort(t.runs.begin(), t.runs.end(), [](const Run& x, const Run& y) { return x.vcn < y.vcn; });
        }
        p += len;
    }
    if (!ok) return err = L"cannot read the file table layout", false;
    return true;
}

struct VolumeSource final : BlockSource {
    UniqueHandle h;
    bool read(u64 offset, void* buffer, u32 bytes) override {
        thread_local UniqueHandle ev(CreateEventW(nullptr, TRUE, FALSE, nullptr));
        OVERLAPPED o{};
        o.Offset = static_cast<DWORD>(offset);
        o.OffsetHigh = static_cast<DWORD>(offset >> 32);
        o.hEvent = ev.get();
        DWORD got = 0;
        if (!ReadFile(h.get(), buffer, bytes, nullptr, &o) && GetLastError() != ERROR_IO_PENDING) return false;
        return GetOverlappedResult(h.get(), &o, &got, TRUE) && got == bytes;
    }
};

}  // namespace

bool parseMft(BlockSource& src, Store& store, const std::function<bool(std::wstring_view, u32)>& exclude,
              const std::atomic<bool>* cancel, std::atomic<double>* progress, MftResult& result, std::wstring& error,
              int threads) {
    Table table{src};
    if (!openTable(src, table, error)) return false;
    const u32 rs = table.recordSize;
    const u64 total = table.bytes / rs;
    if (total > (1ull << 28)) return error = L"the file table is too large", false;
    auto stop = [&] { return cancel && cancel->load(std::memory_order_relaxed); };

    std::vector<Rec> recs(total);
    const u64 perChunk = kChunk / rs, chunks = (total + perChunk - 1) / perChunk;
    std::atomic<u64> next{0}, finished{0}, bad{0};
    std::atomic<bool> readError{false}, noMemory{false};

    if (threads <= 0) threads = static_cast<int>(std::clamp(std::thread::hardware_concurrency(), 2u, 8u));
    struct Local {
        std::vector<ExtraName> names;
        std::vector<Fix> fixes;
    };
    std::vector<Local> locals(threads);

    auto parseRecord = [&](u8* r, u32 no, Local& L, std::wstring& nameBuf,
                           std::vector<std::pair<bool, u32>>& pendingNames) {
        const u16 recFlags = rd<u16>(r + 0x16);
        if (!(recFlags & 1)) return;
        const u64 baseRef = rd<u64>(r + 0x20) & kRefMask;
        const bool isBase = baseRef == 0;
        if (!isBase && baseRef >= total) return;
        const u32 owner = isBase ? no : static_cast<u32>(baseRef);
        Rec local;
        Rec& out = isBase ? recs[no] : local;
        if (isBase) {
            out.state = kUsed;
            if (recFlags & 2) out.state |= kIsDir;
        }
        u64 size = 0, alloc = 0;
        bool link = false;
        forAttributes(r, rs, [&](u32 type, const u8* a, u32 len) {
            const u8* v;
            u32 n;
            switch (type) {
                case 0x10:
                    if (residentValue(a, len, v, n) && n >= 36) {
                        out.ctime = fileTimeToUnix(rd<u64>(v));
                        out.mtime = fileTimeToUnix(rd<u64>(v + 8));
                        out.atime = fileTimeToUnix(rd<u64>(v + 24));
                        out.attrs = rd<u32>(v + 32);
                    }
                    break;
                case 0x30:
                    if (residentValue(a, len, v, n) && n >= 0x42) {
                        const u32 chars = v[0x40];
                        if (v[0x41] == 2 || 0x42 + chars * 2 > n || chars == 0) break;  // 2 = short 8.3 alias
                        const u64 parent = rd<u64>(v) & kRefMask;
                        if (parent >= total) break;
                        const u32 at = static_cast<u32>(nameBuf.size());
                        nameBuf.append(reinterpret_cast<const wchar_t*>(v + 0x42), chars);
                        if (isBase && out.nameLen == 0) {
                            out.parent = static_cast<u32>(parent);
                            out.name = at;
                            out.nameLen = static_cast<u16>(chars);
                            pendingNames.push_back({true, no});
                        } else {
                            L.names.push_back({owner, static_cast<u32>(parent), at, static_cast<u16>(chars)});
                            pendingNames.push_back({false, static_cast<u32>(L.names.size() - 1)});
                        }
                    }
                    break;
                case 0x80:
                    if (!a[8]) {
                        if (residentValue(a, len, v, n)) {
                            if (a[9] == 0) size += n;
                            alloc += (n + 7) & ~7u;
                        }
                    } else if (rd<u64>(a + 0x10) == 0) {  // sizes are only stored with the first piece
                        if (a[9] == 0) size += rd<u64>(a + 0x30);
                        alloc += allocatedSize(a, len);
                    }
                    break;
                case 0xC0:
                    if (residentValue(a, len, v, n) && n >= 4 && IsReparseTagNameSurrogate(rd<u32>(v))) link = true;
                    break;
                default:
                    break;
            }
        });
        if (isBase) {
            out.size = size;
            out.alloc = alloc;
            if (link) out.state |= kIsLink;
        } else if (size || alloc || link) {
            L.fixes.push_back({owner, size, alloc, link});
        }
    };

    auto work = [&](Local& L) {
        try {
            std::vector<u8> buf(kChunk);
            std::wstring nameBuf;
            std::vector<std::pair<bool, u32>> pendingNames;
            while (!stop() && !readError) {
                const u64 c = next.fetch_add(1);
                if (c >= chunks) break;
                const u64 firstRec = c * perChunk, n = std::min(perChunk, total - firstRec);
                // Round up to whole clusters: raw volumes only accept sector-sized reads.
                const u64 want = n * rs;
                if (!table.read(firstRec * rs, buf.data(), want)) {
                    readError = true;
                    break;
                }
                nameBuf.clear();
                pendingNames.clear();
                for (u64 i = 0; i < n; ++i) {
                    u8* r = buf.data() + i * rs;
                    if (rd<u32>(r) == 0) continue;
                    if (!applyFixups(r, rs)) {
                        bad.fetch_add(1, std::memory_order_relaxed);
                        continue;
                    }
                    parseRecord(r, static_cast<u32>(firstRec + i), L, nameBuf, pendingNames);
                }
                if (!nameBuf.empty()) {
                    const u32 base = store.allocNames(static_cast<u32>(nameBuf.size()));
                    memcpy(store.nameAt(base), nameBuf.data(), nameBuf.size() * sizeof(wchar_t));
                    for (auto [main, idx] : pendingNames) (main ? recs[idx].name : L.names[idx].name) += base;
                }
                const u64 done = finished.fetch_add(1) + 1;
                if (progress) progress->store(0.9 * static_cast<double>(done) / static_cast<double>(chunks));
            }
        } catch (const std::bad_alloc&) {
            noMemory = true;
        }
    };
    {
        std::vector<std::thread> pool;
        for (int i = 0; i < threads; ++i) pool.emplace_back(work, std::ref(locals[i]));
        for (auto& t : pool) t.join();
    }
    if (noMemory) throw std::bad_alloc();
    if (readError) return error = L"cannot read the file table", false;
    if (stop()) return error = L"cancelled", false;
    result.records = total;
    result.badRecords = bad;

    std::vector<ExtraName> extras;
    for (auto& L : locals) {
        for (const Fix& f : L.fixes) {
            recs[f.rec].size += f.size;
            recs[f.rec].alloc += f.alloc;
            if (f.link) recs[f.rec].state |= kIsLink;
        }
        for (const ExtraName& x : L.names) {
            Rec& r = recs[x.rec];
            if (r.nameLen == 0) {
                r.parent = x.parent;
                r.name = x.name;
                r.nameLen = x.nameLen;
            } else {
                extras.push_back(x);
            }
        }
    }
    if (total <= kRootRecord || !(recs[kRootRecord].state & kIsDir)) return error = L"no root folder found", false;

    // Group entries by parent folder.
    const u32 n = static_cast<u32>(total);
    std::vector<u32> start(total + 1, 0);
    auto listed = [&](u32 rec) { return rec != kRootRecord && (recs[rec].state & kUsed) && recs[rec].nameLen; };
    for (u32 i = 0; i < n; ++i)
        if (listed(i)) ++start[recs[i].parent + 1];
    for (const auto& x : extras)
        if (listed(x.rec)) ++start[x.parent + 1];
    for (u32 i = 0; i < n; ++i) start[i + 1] += start[i];
    std::vector<u32> entries(start[n]), fill(start.begin(), start.end() - 1);
    for (u32 i = 0; i < n; ++i)
        if (listed(i)) entries[fill[recs[i].parent]++] = i;
    for (u32 i = 0; i < extras.size(); ++i)
        if (listed(extras[i].rec)) entries[fill[extras[i].parent]++] = n + i;
    std::vector<u32>().swap(fill);

    std::vector<bool> multi(total, false);
    for (const auto& x : extras) multi[x.rec] = true;

    // Breadth-first, so every child has a higher index than its folder.
    std::vector<std::pair<u32, u32>> queue{{kRootRecord, 0}};
    const u32 firstNode = store.count();
    std::vector<u32> kept;
    for (size_t q = 0; q < queue.size(); ++q) {
        if ((q & 4095) == 0 && stop()) return error = L"cancelled", false;
        const auto [rec, dirNode] = queue[q];
        kept.clear();
        for (u32 k = start[rec]; k < start[rec + 1]; ++k) {
            const u32 e = entries[k];
            if (exclude) {
                const u32 off = e < n ? recs[e].name : extras[e - n].name;
                const u16 len = e < n ? recs[e].nameLen : extras[e - n].nameLen;
                if (exclude({store.names() + off, len}, dirNode)) continue;
            }
            kept.push_back(e);
        }
        if (kept.empty()) continue;
        const u32 base = store.allocNodes(static_cast<u32>(kept.size()));
        for (u32 i = 0; i < kept.size(); ++i) {
            const u32 e = kept[i], r = e < n ? e : extras[e - n].rec;
            const Rec& R = recs[r];
            Node& o = store.node(base + i);
            o.parent = dirNode;
            o.name = e < n ? R.name : extras[e - n].name;
            o.nameLen = e < n ? R.nameLen : extras[e - n].nameLen;
            o.mtime = R.mtime;
            o.atime = R.atime;
            o.ctime = R.ctime;
            o.attrs = R.attrs;
            if (R.state & kIsLink) o.flags |= kLink;
            if (R.state & kIsDir) {
                o.flags |= kDir;
                o.attrs |= FILE_ATTRIBUTE_DIRECTORY;
                if (!(R.state & kIsLink)) queue.push_back({r, base + i});
            } else {
                o.size = R.size;
                o.alloc = R.alloc;
                if (o.attrs & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN)) o.flags |= kCloud;
                if (multi[r] && R.alloc) result.hardLinks.push_back({r, base + i});
            }
        }
        store.publishChildren(dirNode, base, static_cast<u32>(kept.size()));
    }

    // One backwards pass adds everything up.
    for (u32 i = store.count(); i-- > firstNode;) {
        const Node& c = store.node(i);
        Node& p = store.node(c.parent);
        p.size += c.size;
        p.alloc += c.alloc;
        if (c.flags & kDir) {
            p.files += c.files;
            p.dirs += c.dirs + 1;
        } else {
            p.files += 1;
        }
        // A folder's own timestamp only matters when nothing below it is newer.
        p.mtime = std::max(p.mtime, c.mtime);
    }
    if (progress) progress->store(0.97);
    return true;
}

// Compares a sample of results with what Windows itself reports.
static bool plausible(const Scan& scan) {
    const Store& s = scan.store();
    const u32 count = s.count();
    u32 tried = 0, seen = 0, equal = 0;
    const u32 step = std::max(1u, count / 600);
    for (u32 i = 1 + step / 2; i < count && tried < 600; i += step) {
        if (s.isDir(i)) continue;
        const std::wstring p = s.path(i);
        if (p.size() > 3 && p[3] == L'$') continue;
        ++tried;
        WIN32_FILE_ATTRIBUTE_DATA d;
        if (!GetFileAttributesExW(longPath(p).c_str(), GetFileExInfoStandard, &d)) continue;
        ++seen;
        if (((static_cast<u64>(d.nFileSizeHigh) << 32) | d.nFileSizeLow) == s.size(i)) ++equal;
    }
    if (tried == 0) return true;
    return seen * 2 >= tried && equal * 10 >= seen * 9;
}

bool scanMft(Scan& scan, std::wstring& why) {
    VolumeSource src;
    src.h.reset(CreateFileW((L"\\\\.\\" + scan.root_.substr(0, 2)).c_str(), GENERIC_READ,
                            FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, nullptr));
    if (src.h.get() == INVALID_HANDLE_VALUE) return why = L"cannot open the drive", false;

    std::function<bool(std::wstring_view, u32)> exclude;
    if (!scan.opt_.excludes.empty())
        exclude = [&scan](std::wstring_view name, u32 parent) {
            if (!scan.isExcluded(name, parent)) return false;
            scan.excluded.fetch_add(1);
            return true;
        };
    MftResult res;
    if (!parseMft(src, *scan.store_, exclude, &scan.cancel_, &scan.progress, res, why)) return false;
    if (!plausible(scan)) return why = L"the file table did not match the folders on disk", false;

    std::vector<Scan::HardLink> links;
    links.reserve(res.hardLinks.size());
    for (auto [id, node] : res.hardLinks) links.push_back({id, node});
    scan.dedupeHardLinks(links);
    scan.method = L"NTFS file table";
    return true;
}

}  // namespace dc
