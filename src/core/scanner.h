// Runs a scan in the background and fills a Store.
#pragma once
#include <mutex>
#include <condition_variable>
#include <string>
#include <thread>

#include "store.h"

namespace dc {

struct ScanOptions {
    int threads = 0;                      // 0 = pick for the drive type
    std::vector<std::wstring> excludes;   // wildcard on the name, or on the full path if it has a '\'
    bool allowMft = true;                 // read the NTFS file table directly when permitted
};

enum class ScanState { Idle, Running, Done, Cancelled, Failed };

struct VolumeInfo {
    std::wstring root;         // "C:\"
    std::wstring label;
    std::wstring fileSystem;
    u64 total = 0, free = 0;
    u32 cluster = 4096;
    UINT type = DRIVE_UNKNOWN;
    bool ready = false;
    bool rotational = false;   // only known for local drives
};
VolumeInfo volumeInfo(const std::wstring& path, bool probeDisk = false);
std::vector<VolumeInfo> listVolumes();
bool isElevated();

class Scan {
public:
    Scan(std::wstring root, ScanOptions options);
    ~Scan();
    Scan(const Scan&) = delete;
    Scan& operator=(const Scan&) = delete;

    void start();                         // whole root
    void refresh(u32 dir);                // one branch of a finished scan
    void cancel() { cancel_.store(true); wake(); }
    void wait();

    ScanState state() const { return state_.load(std::memory_order_acquire); }
    bool running() const { return state() == ScanState::Running; }
    bool cancelled() const { return cancel_.load(std::memory_order_relaxed); }
    double seconds() const;
    std::wstring currentPath() const;
    std::wstring error() const;

    const std::wstring& root() const { return root_; }
    Store& store() { return *store_; }
    const Store& store() const { return *store_; }

    std::atomic<u64> denied{0};
    std::atomic<u64> excluded{0};
    std::atomic<u64> hardLinks{0};
    std::atomic<double> progress{-1.0};   // 0..1 when known
    std::wstring method;                  // set before the scan ends
    VolumeInfo volume;
    u32 finishedAt = 0;                   // unix time

    std::function<void()> onDone;         // called on a worker thread

    // Used by the snapshot loader.
    void markLoaded(u32 when, double secs);
    bool isExcluded(std::wstring_view name, u32 parent) const;

private:
    struct HardLink {
        u64 id;
        u32 node;
    };
    struct Worker;

    void run(u32 top);
    void walkParallel(u32 top);
    void workerLoop(Worker& w);
    void listFolder(Worker& w, u32 dir);
    void push(const std::vector<u32>& dirs);
    void wake();
    void dedupeHardLinks(std::vector<HardLink>& links);
    void fail(std::wstring message);
    void finish();
    friend bool scanMft(Scan&, std::wstring&);

    std::wstring root_;
    ScanOptions opt_;
    std::unique_ptr<Store> store_;
    std::thread thread_;
    std::atomic<ScanState> state_{ScanState::Idle};
    std::atomic<bool> cancel_{false};
    std::atomic<u32> current_{0};
    u64 startTick_ = 0;
    std::atomic<double> seconds_{0};

    std::mutex mu_;
    std::condition_variable cv_;
    std::vector<u32> queue_;
    std::atomic<i64> pending_{0};
    int waiting_ = 0;
    mutable std::mutex errMu_;
    std::wstring error_;
    std::atomic<bool> failed_{false};
    bool ntfs_ = false;
};

}  // namespace dc
