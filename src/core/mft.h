// Reads the NTFS Master File Table directly. Needs administrator rights on a real drive.
#pragma once
#include "store.h"

namespace dc {

class Scan;

// Random access to a volume (or, in the tests, to an image in memory). Must be thread-safe.
struct BlockSource {
    virtual ~BlockSource() = default;
    virtual bool read(u64 offset, void* buffer, u32 bytes) = 0;
};

struct MftResult {
    u64 records = 0;
    u64 badRecords = 0;
    std::vector<std::pair<u64, u32>> hardLinks;  // (file record, node) for files with several names
};

// Parses the whole table into `store` below node 0. `store` must only hold the root.
bool parseMft(BlockSource& src, Store& store, const std::function<bool(std::wstring_view, u32)>& exclude,
              const std::atomic<bool>* cancel, std::atomic<double>* progress, MftResult& result, std::wstring& error,
              int threads = 0);

// Full fast scan of a drive. Returns false (with a reason) if the caller should fall back to the normal scan.
bool scanMft(Scan& scan, std::wstring& why);

}  // namespace dc
