#include "scanner.h"

#include <winioctl.h>
#include <winternl.h>

#include <execution>

#include "mft.h"

#pragma comment(lib, "ntdll.lib")
#pragma comment(lib, "advapi32.lib")

extern "C" NTSTATUS NTAPI NtQueryDirectoryFile(HANDLE, HANDLE, PIO_APC_ROUTINE, PVOID, PIO_STATUS_BLOCK, PVOID, ULONG,
                                               FILE_INFORMATION_CLASS, BOOLEAN, PUNICODE_STRING, BOOLEAN);

namespace dc {

namespace {

constexpr auto kIdFullDirInfo = static_cast<FILE_INFORMATION_CLASS>(38);
constexpr NTSTATUS kNoMoreFiles = static_cast<NTSTATUS>(0x80000006L);
constexpr ULONG kListBuffer = 64 * 1024;

struct IdFullDirInfo {
    ULONG NextEntryOffset;
    ULONG FileIndex;
    LARGE_INTEGER CreationTime;
    LARGE_INTEGER LastAccessTime;
    LARGE_INTEGER LastWriteTime;
    LARGE_INTEGER ChangeTime;
    LARGE_INTEGER EndOfFile;
    LARGE_INTEGER AllocationSize;
    ULONG FileAttributes;
    ULONG FileNameLength;
    ULONG EaSize;  // holds the reparse tag for reparse points
    LARGE_INTEGER FileId;
    WCHAR FileName[1];
};

u64 u64Of(const FILETIME& f) { return (static_cast<u64>(f.dwHighDateTime) << 32) | f.dwLowDateTime; }

void enableBackupPrivilege() {
    HANDLE raw = nullptr;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &raw)) return;
    UniqueHandle token(raw);
    TOKEN_PRIVILEGES tp{};
    tp.PrivilegeCount = 1;
    tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    if (LookupPrivilegeValueW(nullptr, SE_BACKUP_NAME, &tp.Privileges[0].Luid))
        AdjustTokenPrivileges(token.get(), FALSE, &tp, 0, nullptr, nullptr);
}

bool hasSeekPenalty(const std::wstring& root) {
    if (root.size() < 2 || root[1] != L':') return false;
    UniqueHandle h(CreateFileW((L"\\\\.\\" + root.substr(0, 2)).c_str(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                               OPEN_EXISTING, 0, nullptr));
    if (h.get() == INVALID_HANDLE_VALUE) return false;
    STORAGE_PROPERTY_QUERY q{};
    q.PropertyId = StorageDeviceSeekPenaltyProperty;
    q.QueryType = PropertyStandardQuery;
    DEVICE_SEEK_PENALTY_DESCRIPTOR d{};
    DWORD got = 0;
    if (!DeviceIoControl(h.get(), IOCTL_STORAGE_QUERY_PROPERTY, &q, sizeof q, &d, sizeof d, &got, nullptr)) return false;
    return d.IncursSeekPenalty != FALSE;
}

}  // namespace

bool isElevated() {
    HANDLE raw = nullptr;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw)) return false;
    UniqueHandle token(raw);
    TOKEN_ELEVATION e{};
    DWORD n = 0;
    return GetTokenInformation(token.get(), TokenElevation, &e, sizeof e, &n) && e.TokenIsElevated;
}

VolumeInfo volumeInfo(const std::wstring& path, bool probeDisk) {
    VolumeInfo v;
    wchar_t root[MAX_PATH + 1] = L"";
    if (!GetVolumePathNameW(path.c_str(), root, MAX_PATH)) return v;
    v.root = root;
    v.type = GetDriveTypeW(root);
    ULARGE_INTEGER avail, total, free;
    if (GetDiskFreeSpaceExW(root, &avail, &total, &free)) {
        v.total = total.QuadPart;
        v.free = free.QuadPart;
        v.ready = true;
    }
    wchar_t label[MAX_PATH + 1] = L"", fs[MAX_PATH + 1] = L"";
    if (GetVolumeInformationW(root, label, MAX_PATH, nullptr, nullptr, nullptr, fs, MAX_PATH)) {
        v.label = label;
        v.fileSystem = fs;
    }
    DWORD spc = 0, bps = 0, fc = 0, tc = 0;
    if (GetDiskFreeSpaceW(root, &spc, &bps, &fc, &tc) && spc && bps) v.cluster = spc * bps;
    if (probeDisk && v.type == DRIVE_FIXED) v.rotational = hasSeekPenalty(v.root);
    return v;
}

std::vector<VolumeInfo> listVolumes() {
    std::vector<VolumeInfo> out;
    // Empty card readers must not raise a "please insert a disk" box.
    DWORD old = 0;
    SetThreadErrorMode(SEM_FAILCRITICALERRORS, &old);
    const DWORD mask = GetLogicalDrives();
    for (int i = 0; i < 26; ++i) {
        if (!(mask & (1u << i))) continue;
        std::wstring root = {static_cast<wchar_t>(L'A' + i), L':', L'\\'};
        VolumeInfo v = volumeInfo(root);
        if (v.ready) out.push_back(std::move(v));
    }
    SetThreadErrorMode(old, nullptr);
    return out;
}

struct Scan::Worker {
    std::unique_ptr<u8[]> buffer{new u8[kListBuffer]};
    std::vector<Node> batch;
    std::wstring names;
    std::vector<u32> subdirs;
    std::vector<HardLink> links;
};

Scan::Scan(std::wstring root, ScanOptions options)
    : root_(normalizeRoot(std::move(root))), opt_(std::move(options)), store_(std::make_unique<Store>()) {
    const u32 r = store_->allocNodes(1);
    Node& n = store_->node(r);
    n.parent = kNone;
    n.flags = kDir;
    n.attrs = FILE_ATTRIBUTE_DIRECTORY;
    n.nameLen = static_cast<u16>(std::min<size_t>(root_.size(), 0xFFFF));
    n.name = store_->allocNames(n.nameLen);
    memcpy(store_->nameAt(n.name), root_.data(), n.nameLen * sizeof(wchar_t));
    volume = volumeInfo(root_);
    ntfs_ = equalsNoCase(volume.fileSystem, L"NTFS");
}

Scan::~Scan() {
    cancel();
    wait();
}

void Scan::wait() {
    if (thread_.joinable()) thread_.join();
}

void Scan::start() { refresh(0); }

void Scan::refresh(u32 dir) {
    if (running()) return;
    wait();
    cancel_.store(false);
    failed_.store(false);
    progress.store(-1.0);
    startTick_ = GetTickCount64();
    state_.store(ScanState::Running, std::memory_order_release);
    thread_ = std::thread([this, dir] { run(dir); });
}

double Scan::seconds() const {
    return running() ? static_cast<double>(GetTickCount64() - startTick_) / 1000.0 : seconds_.load();
}

std::wstring Scan::currentPath() const { return store_->path(current_.load(std::memory_order_relaxed)); }

std::wstring Scan::error() const {
    std::lock_guard lock(errMu_);
    return error_;
}

void Scan::fail(std::wstring message) {
    {
        std::lock_guard lock(errMu_);
        if (error_.empty()) error_ = std::move(message);
    }
    failed_.store(true);
    cancel();
}

void Scan::markLoaded(u32 when, double secs) {
    finishedAt = when;
    seconds_.store(secs);
    state_.store(ScanState::Done, std::memory_order_release);
}

void Scan::wake() {
    std::lock_guard lock(mu_);
    cv_.notify_all();
}

bool Scan::isExcluded(std::wstring_view name, u32 parent) const {
    std::wstring full;
    for (const auto& p : opt_.excludes) {
        if (p.find(L'\\') == std::wstring::npos) {
            if (wildcardMatch(p, name)) return true;
        } else {
            if (full.empty()) full = joinPath(store_->path(parent), name);
            if (wildcardMatch(p, full)) return true;
        }
    }
    return false;
}

void Scan::run(u32 top) {
    SetThreadDescription(GetCurrentThread(), L"scan");
    LARGE_INTEGER f, t0, t1;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&t0);
    enableBackupPrivilege();
    if (top == 0) {
        denied = excluded = hardLinks = 0;
    } else {
        denied = 0;
    }
    if (store_->childCount(top)) store_->detachChildren(top);
    std::atomic_ref<u16>(store_->node(top).flags).fetch_and(static_cast<u16>(~kDenied));

    try {
        bool done = false;
        const bool wholeDrive = top == 0 && equalsNoCase(root_, volume.root) && volume.type != DRIVE_REMOTE;
        if (opt_.allowMft && wholeDrive && ntfs_ && isElevated()) {
            std::wstring why;
            done = scanMft(*this, why);
            if (!done && !cancelled()) {
                if (store_->childCount(0)) store_->detachChildren(0);
                denied = excluded = hardLinks = 0;
                progress.store(-1.0);
            }
        }
        if (!done && !cancelled()) walkParallel(top);
    } catch (const std::bad_alloc&) {
        fail(L"Not enough memory to hold the scan.");
    }
    QueryPerformanceCounter(&t1);
    seconds_.store(static_cast<double>(t1.QuadPart - t0.QuadPart) / static_cast<double>(f.QuadPart));
    finish();
}

void Scan::finish() {
    finishedAt = unixNow();
    VolumeInfo v = volumeInfo(root_);
    if (v.ready) {
        volume.total = v.total;
        volume.free = v.free;
    }
    progress.store(1.0);
    state_.store(failed_ ? ScanState::Failed : cancelled() ? ScanState::Cancelled : ScanState::Done,
                 std::memory_order_release);
    if (onDone) onDone();
}

void Scan::walkParallel(u32 top) {
    int threads = opt_.threads;
    if (threads <= 0) {
        const int cores = static_cast<int>(std::max(2u, std::thread::hardware_concurrency()));
        if (volume.type == DRIVE_REMOTE) threads = std::min(cores, 8);
        else if (volumeInfo(root_, true).rotational) threads = 4;  // more would only make the disk heads jump
        else threads = std::min(cores, 12);  // measured: opening folders stops scaling around here
    }
    method = std::to_wstring(threads) + L" threads";
    queue_.assign(1, top);
    pending_.store(1);
    waiting_ = 0;

    std::vector<Worker> workers(threads);
    std::vector<std::thread> pool;
    pool.reserve(threads);
    for (auto& w : workers)
        pool.emplace_back([this, &w] {
            try {
                workerLoop(w);
            } catch (const std::bad_alloc&) {
                fail(L"Not enough memory to hold the scan.");
            }
        });
    for (auto& t : pool) t.join();
    queue_.clear();

    if (ntfs_ && !cancelled()) {
        std::vector<HardLink> all;
        size_t n = 0;
        for (auto& w : workers) n += w.links.size();
        all.reserve(n);
        for (auto& w : workers) {
            all.insert(all.end(), w.links.begin(), w.links.end());
            std::vector<HardLink>().swap(w.links);
        }
        dedupeHardLinks(all);
    }
}

void Scan::push(const std::vector<u32>& dirs) {
    if (dirs.empty()) return;
    pending_.fetch_add(static_cast<i64>(dirs.size()));
    std::lock_guard lock(mu_);
    // Reversed so the first folders are popped first.
    queue_.insert(queue_.end(), dirs.rbegin(), dirs.rend());
    if (waiting_ > 0) {
        if (dirs.size() == 1) cv_.notify_one();
        else cv_.notify_all();
    }
}

void Scan::workerLoop(Worker& w) {
    SetThreadDescription(GetCurrentThread(), L"scan worker");
    DWORD old = 0;
    SetThreadErrorMode(SEM_FAILCRITICALERRORS, &old);
    for (;;) {
        u32 dir;
        {
            std::unique_lock lock(mu_);
            while (queue_.empty() && pending_.load() > 0 && !cancelled()) {
                ++waiting_;
                cv_.wait(lock);
                --waiting_;
            }
            if (cancelled() || queue_.empty()) return;
            dir = queue_.back();
            queue_.pop_back();
        }
        listFolder(w, dir);
        push(w.subdirs);
        if (pending_.fetch_sub(1) == 1) wake();
    }
}

void Scan::listFolder(Worker& w, u32 dir) {
    w.batch.clear();
    w.names.clear();
    w.subdirs.clear();
    const std::wstring path = longPath(store_->path(dir));
    current_.store(dir, std::memory_order_relaxed);

    // The scan root may itself be a link the user picked on purpose, so only that one is followed.
    const DWORD flags = FILE_FLAG_BACKUP_SEMANTICS | (dir == 0 ? 0 : FILE_FLAG_OPEN_REPARSE_POINT);
    UniqueHandle h(CreateFileW(path.c_str(), FILE_LIST_DIRECTORY | SYNCHRONIZE,
                               FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING, flags,
                               nullptr));
    if (h.get() == INVALID_HANDLE_VALUE) {
        const DWORD e = GetLastError();
        if (dir == 0) {
            fail(L"Could not open " + root_ + (e == ERROR_ACCESS_DENIED ? L" (access denied)." : L"."));
        } else if (e == ERROR_FILE_NOT_FOUND || e == ERROR_PATH_NOT_FOUND) {
            // Gone since its parent was listed.
        } else {
            store_->setFlag(dir, kDenied);
            denied.fetch_add(1, std::memory_order_relaxed);
        }
        return;
    }

    u64 size = 0, alloc = 0;
    u32 files = 0, dirs = 0, newest = 0;

    auto add = [&](std::wstring_view name, DWORD attrs, u32 tag, u64 fileSize, u64 fileAlloc, u64 mt, u64 at, u64 ct,
                   u64 id) {
        if (name == L"." || name == L"..") return;
        if (!opt_.excludes.empty() && isExcluded(name, dir)) {
            excluded.fetch_add(1, std::memory_order_relaxed);
            return;
        }
        Node n{};
        n.parent = dir;
        n.attrs = attrs;
        n.mtime = fileTimeToUnix(mt);
        n.atime = fileTimeToUnix(at);
        n.ctime = fileTimeToUnix(ct);
        n.nameLen = static_cast<u16>(name.size());
        n.name = static_cast<u32>(w.names.size());
        if ((attrs & FILE_ATTRIBUTE_REPARSE_POINT) && IsReparseTagNameSurrogate(tag)) n.flags |= kLink;
        if (attrs & FILE_ATTRIBUTE_DIRECTORY) {
            n.flags |= kDir;
            ++dirs;
        } else {
            n.size = fileSize;
            n.alloc = fileAlloc;
            if (attrs & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN)) n.flags |= kCloud;
            size += fileSize;
            alloc += fileAlloc;
            ++files;
            newest = std::max(newest, n.mtime);
            n.reserved = static_cast<u32>(id);  // replaced below
            if (ntfs_ && fileAlloc && id) w.links.push_back({id, static_cast<u32>(w.batch.size())});
        }
        w.names.append(name);
        w.batch.push_back(n);
    };

    const size_t linksBefore = w.links.size();
    IO_STATUS_BLOCK io{};
    bool first = true, useFallback = false;
    while (!cancelled()) {
        const NTSTATUS st = NtQueryDirectoryFile(h.get(), nullptr, nullptr, nullptr, &io, w.buffer.get(), kListBuffer,
                                                 kIdFullDirInfo, FALSE, nullptr, first ? TRUE : FALSE);
        if (st == kNoMoreFiles) break;
        if (st < 0) {
            if (first) useFallback = true;
            break;
        }
        first = false;
        if (io.Information == 0) break;
        const u8* p = w.buffer.get();
        for (;;) {
            const auto* e = reinterpret_cast<const IdFullDirInfo*>(p);
            add({e->FileName, e->FileNameLength / sizeof(wchar_t)}, e->FileAttributes, e->EaSize,
                static_cast<u64>(e->EndOfFile.QuadPart), static_cast<u64>(e->AllocationSize.QuadPart),
                static_cast<u64>(e->LastWriteTime.QuadPart), static_cast<u64>(e->LastAccessTime.QuadPart),
                static_cast<u64>(e->CreationTime.QuadPart), static_cast<u64>(e->FileId.QuadPart));
            if (!e->NextEntryOffset) break;
            p += e->NextEntryOffset;
        }
    }

    if (useFallback) {
        // Some network and virtual file systems only support the classic call.
        WIN32_FIND_DATAW fd;
        HANDLE fh = FindFirstFileExW(joinPath(path, L"*").c_str(), FindExInfoBasic, &fd, FindExSearchNameMatch, nullptr,
                                     FIND_FIRST_EX_LARGE_FETCH);
        if (fh == INVALID_HANDLE_VALUE) {
            if (GetLastError() != ERROR_FILE_NOT_FOUND) {
                store_->setFlag(dir, kDenied);
                denied.fetch_add(1, std::memory_order_relaxed);
            }
        } else {
            const u64 cl = std::max<u32>(volume.cluster, 1);
            do {
                const u64 sz = (static_cast<u64>(fd.nFileSizeHigh) << 32) | fd.nFileSizeLow;
                const u64 al = (fd.dwFileAttributes & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) ? 0 : (sz + cl - 1) / cl * cl;
                add(fd.cFileName, fd.dwFileAttributes, fd.dwReserved0, sz, al, u64Of(fd.ftLastWriteTime),
                    u64Of(fd.ftLastAccessTime), u64Of(fd.ftCreationTime), 0);
            } while (!cancelled() && FindNextFileW(fh, &fd));
            FindClose(fh);
        }
    }

    if (w.batch.empty()) return;
    const u32 base = store_->allocNodes(static_cast<u32>(w.batch.size()));
    const u32 nameBase = store_->allocNames(static_cast<u32>(w.names.size()));
    memcpy(store_->nameAt(nameBase), w.names.data(), w.names.size() * sizeof(wchar_t));
    for (size_t i = 0; i < w.batch.size(); ++i) {
        Node& n = w.batch[i];
        n.name += nameBase;
        n.reserved = 0;
        if ((n.flags & kDir) && !(n.flags & kLink)) w.subdirs.push_back(base + static_cast<u32>(i));
    }
    memcpy(&store_->node(base), w.batch.data(), w.batch.size() * sizeof(Node));
    for (size_t i = linksBefore; i < w.links.size(); ++i) w.links[i].node += base;
    store_->publishChildren(dir, base, static_cast<u32>(w.batch.size()));
    store_->addTotals(dir, size, alloc, files, dirs, newest);
}

void Scan::dedupeHardLinks(std::vector<HardLink>& links) {
    // Files with several names share one set of clusters. Count those clusters once, always at the
    // same name, so two scans of an unchanged disk give the same numbers.
    std::sort(std::execution::par, links.begin(), links.end(), [](const HardLink& a, const HardLink& b) {
        return a.id != b.id ? a.id < b.id : a.node < b.node;
    });
    u64 dups = 0;
    for (size_t i = 0; i < links.size();) {
        size_t j = i + 1;
        while (j < links.size() && links[j].id == links[i].id) ++j;
        if (j - i > 1) {
            size_t best = i;
            std::wstring bestPath = store_->path(links[i].node);
            for (size_t k = i + 1; k < j; ++k) {
                std::wstring p = store_->path(links[k].node);
                if (p.size() != bestPath.size() ? p.size() < bestPath.size() : p < bestPath) {
                    best = k;
                    bestPath = std::move(p);
                }
            }
            for (size_t k = i; k < j; ++k) {
                if (k == best) continue;
                Node& n = store_->node(links[k].node);
                const u64 a = std::atomic_ref<u64>(n.alloc).exchange(0, std::memory_order_relaxed);
                store_->setFlag(links[k].node, kHardDup);
                store_->subTotals(n.parent, 0, a, 0, 0);
                ++dups;
            }
        }
        i = j;
    }
    hardLinks.fetch_add(dups);
}

}  // namespace dc
