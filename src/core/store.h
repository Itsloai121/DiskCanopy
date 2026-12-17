// The scan result tree.
//
// Every file and folder is one 64-byte Node in a single growable array. Memory is
// reserved up front and committed as it fills, so a Node never moves: the interface
// can read the tree while scan threads are still adding to it.
#pragma once
#include <mutex>

#include "common.h"

namespace dc {

enum NodeFlags : u16 {
    kDir = 1,
    kLink = 2,        // junction / symlink / mount point: listed, never followed
    kDenied = 4,      // folder could not be opened
    kHardDup = 8,     // another name of a file that is already counted on disk
    kRemoved = 16,    // deleted through the app
    kCloud = 32,      // online-only placeholder
};

struct Node {
    u64 size;        // folders: total of everything below
    u64 alloc;       // bytes really used on disk
    u32 mtime;       // folders: newest change below
    u32 atime;
    u32 ctime;
    u32 parent;
    u64 kids;        // low half: first child, high half: child count (children are contiguous)
    u32 files;       // files below (folders only)
    u32 dirs;        // folders below (folders only)
    u32 name;        // offset into the name arena
    u16 nameLen;
    u16 flags;
    u32 attrs;       // FILE_ATTRIBUTE_*
    u32 reserved;
};
static_assert(sizeof(Node) == 64);

template <class T>
inline T loadRelaxed(const T& v) {
    return std::atomic_ref<T>(const_cast<T&>(v)).load(std::memory_order_relaxed);
}

// Reserved address range that is committed piece by piece.
class VirtualArena {
public:
    explicit VirtualArena(u64 reserveBytes);
    ~VirtualArena();
    VirtualArena(const VirtualArena&) = delete;
    VirtualArena& operator=(const VirtualArena&) = delete;
    void ensure(u64 bytes);  // throws std::bad_alloc
    u8* data() const { return base_; }
    u64 committed() const { return committed_.load(std::memory_order_relaxed); }

private:
    u8* base_ = nullptr;
    u64 reserved_ = 0;
    std::atomic<u64> committed_{0};
    std::mutex mu_;
};

class Store {
public:
    Store();

    Node& node(u32 i) { return nodes()[i]; }
    const Node& node(u32 i) const { return nodes()[i]; }
    u32 count() const { return static_cast<u32>(nodeCount_.load(std::memory_order_acquire)); }
    u64 memoryUsed() const { return nodeMem_.committed() + nameMem_.committed(); }

    std::wstring_view name(u32 i) const {
        const Node& n = node(i);
        return {names() + n.name, n.nameLen};
    }
    const wchar_t* names() const { return reinterpret_cast<const wchar_t*>(nameMem_.data()); }
    u64 nameChars() const { return nameCount_.load(std::memory_order_relaxed); }

    // The child range is one atomic value, so readers never see a half-updated range.
    struct Range {
        u32 first, count;
    };
    Range children(u32 i) const {
        const u64 k = std::atomic_ref<u64>(const_cast<u64&>(node(i).kids)).load(std::memory_order_acquire);
        return {static_cast<u32>(k), static_cast<u32>(k >> 32)};
    }
    u32 childCount(u32 i) const { return children(i).count; }
    u64 size(u32 i) const { return loadRelaxed(node(i).size); }
    u64 alloc(u32 i) const { return loadRelaxed(node(i).alloc); }
    u32 files(u32 i) const { return loadRelaxed(node(i).files); }
    u32 dirs(u32 i) const { return loadRelaxed(node(i).dirs); }
    u32 mtime(u32 i) const { return loadRelaxed(node(i).mtime); }
    u16 flags(u32 i) const { return loadRelaxed(node(i).flags); }
    bool isDir(u32 i) const { return (flags(i) & kDir) != 0; }
    bool removed(u32 i) const { return (flags(i) & kRemoved) != 0; }

    void setFlag(u32 i, u16 f) { std::atomic_ref<u16>(node(i).flags).fetch_or(f, std::memory_order_relaxed); }

    u32 allocNodes(u32 n);           // thread-safe, zero-initialised, contiguous
    u32 allocNames(u32 chars);       // thread-safe
    wchar_t* nameAt(u32 off) { return reinterpret_cast<wchar_t*>(nameMem_.data()) + off; }
    void publishChildren(u32 parent, u32 first, u32 n);

    // Adds totals to `dir` and all folders above it.
    void addTotals(u32 dir, u64 size, u64 alloc, u32 files, u32 dirs, u32 newest);
    void subTotals(u32 dir, u64 size, u64 alloc, u32 files, u32 dirs);

    void detachChildren(u32 dir);    // before rescanning one branch
    void removeNode(u32 i);          // after deleting it from disk

    std::wstring path(u32 i) const;  // full path; node 0's name is the root path
    u32 findPath(std::wstring_view path) const;
    u32 findChild(u32 dir, std::wstring_view name) const;

    template <class F>
    void forChildren(u32 dir, F&& f) const {
        const auto [first, n] = children(dir);
        for (u32 i = first; i < first + n; ++i)
            if (!removed(i)) f(i);
    }
    // Visits `top` and everything below it. Return false from f to stop.
    template <class F>
    bool walk(u32 top, F&& f) const {
        std::vector<u32> stack;
        if (removed(top)) return true;
        if (!f(top)) return false;
        if (isDir(top)) stack.push_back(top);
        while (!stack.empty()) {
            const u32 d = stack.back();
            stack.pop_back();
            const auto [first, n] = children(d);
            for (u32 i = first; i < first + n; ++i) {
                const u16 fl = flags(i);
                if (fl & kRemoved) continue;
                if (!f(i)) return false;
                if (fl & kDir) stack.push_back(i);
            }
        }
        return true;
    }

private:
    Node* nodes() const { return reinterpret_cast<Node*>(nodeMem_.data()); }
    VirtualArena nodeMem_;
    VirtualArena nameMem_;
    std::atomic<u64> nodeCount_{0};
    std::atomic<u64> nameCount_{0};
};

}  // namespace dc
