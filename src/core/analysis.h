// Everything computed from a finished (or still growing) tree: file types, ages, largest files,
// owners, search and duplicates. All functions are read-only and safe to call from any thread.
#pragma once
#include "store.h"

namespace dc {

using Cancel = std::function<bool()>;  // returns true when the result is no longer wanted

enum class Metric { Size, Alloc, Files };

inline u64 metricOf(const Store& s, u32 i, Metric m) {
    switch (m) {
        case Metric::Size: return s.size(i);
        case Metric::Alloc: return s.alloc(i);
        default: return s.isDir(i) ? s.files(i) : 1;
    }
}

enum class Category : u8 { Video, Image, Audio, Document, Archive, Code, Program, Other, Count };
constexpr int kCategories = static_cast<int>(Category::Count);
const wchar_t* categoryName(Category c);
Category categoryOf(std::wstring_view extension);
Category fileCategory(std::wstring_view fileName);

struct Totals {
    u64 size = 0, alloc = 0, files = 0;
    void add(u64 s, u64 a) {
        size += s;
        alloc += a;
        ++files;
    }
    u64 get(Metric m) const { return m == Metric::Size ? size : m == Metric::Alloc ? alloc : files; }
};

struct TypeRow {
    std::wstring ext;  // lower case, empty = no extension
    Category category = Category::Other;
    Totals t;
};
struct AgeRow {
    const wchar_t* label;
    Totals t;
};
struct OwnerRow {
    std::wstring name;
    Totals t;
};

struct Breakdown {
    std::vector<TypeRow> types;  // largest first
    Totals categories[kCategories];
    std::vector<AgeRow> ages;    // newest first, by last change
    std::vector<u32> top;        // largest files
    Totals all;
};
bool analyze(const Store& s, u32 dir, size_t topCount, Breakdown& out, const Cancel& cancel);

bool analyzeOwners(const Store& s, u32 dir, std::vector<OwnerRow>& out, std::atomic<u64>* done, const Cancel& cancel);

struct Query {
    std::wstring text;        // "*.mp4; *.mkv", "report", or a regular expression
    bool regex = false;
    u64 minSize = 0;
    u64 maxSize = ~0ull;
    u32 changedAfter = 0;
    u32 changedBefore = 0xFFFFFFFF;
    bool files = true, folders = true;
};
// Understands plain text, wildcards, /regex/, and size:>100mb size:<1gb older:1y newer:7d type:file|folder ext:mp4
Query parseQuery(std::wstring_view text, std::wstring& error);
bool search(const Store& s, u32 dir, const Query& q, std::vector<u32>& out, std::wstring& error, const Cancel& cancel);

struct DuplicateGroup {
    u64 size = 0;
    std::vector<u32> files;
    u64 wasted() const { return size * (files.size() - 1); }
};
struct DuplicateProgress {
    std::atomic<u64> bytesDone{0}, bytesTotal{0};
    std::atomic<int> stage{0};  // 1 grouping, 2 comparing starts, 3 comparing whole files
};
// Groups byte-identical files (SHA-256 over the full content). Online-only files are never opened.
bool findDuplicates(const Store& s, u32 dir, u64 minSize, std::vector<DuplicateGroup>& out, DuplicateProgress& progress,
                    const Cancel& cancel);

u64 parseSize(std::wstring_view s, bool& ok);  // "1.5gb"
u32 parseAge(std::wstring_view s, bool& ok);   // "30d", "6m", "2y" -> seconds

}  // namespace dc
