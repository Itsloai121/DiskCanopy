#include "store.h"

#include <new>

namespace dc {

static constexpr u64 kMaxNodes = 1ull << 28;    // 268 million entries
static constexpr u64 kMaxNameChars = 1ull << 32;
static constexpr u64 kCommitStep = 8ull << 20;

VirtualArena::VirtualArena(u64 reserveBytes) : reserved_(reserveBytes) {
    base_ = static_cast<u8*>(VirtualAlloc(nullptr, reserveBytes, MEM_RESERVE, PAGE_READWRITE));
    if (!base_) throw std::bad_alloc();
}

VirtualArena::~VirtualArena() {
    if (base_) VirtualFree(base_, 0, MEM_RELEASE);
}

void VirtualArena::ensure(u64 bytes) {
    if (bytes <= committed_.load(std::memory_order_acquire)) return;
    std::lock_guard lock(mu_);
    u64 have = committed_.load(std::memory_order_relaxed);
    if (bytes <= have) return;
    if (bytes > reserved_) throw std::bad_alloc();
    u64 want = std::min(reserved_, (bytes + kCommitStep - 1) / kCommitStep * kCommitStep);
    if (!VirtualAlloc(base_ + have, want - have, MEM_COMMIT, PAGE_READWRITE)) throw std::bad_alloc();
    committed_.store(want, std::memory_order_release);
}

Store::Store() : nodeMem_(kMaxNodes * sizeof(Node)), nameMem_(kMaxNameChars * sizeof(wchar_t)) {}

u32 Store::allocNodes(u32 n) {
    const u64 at = nodeCount_.load(std::memory_order_relaxed);
    if (at + n > kMaxNodes) throw std::bad_alloc();
    nodeMem_.ensure((at + n) * sizeof(Node));
    const u64 first = nodeCount_.fetch_add(n, std::memory_order_acq_rel);
    if (first + n > kMaxNodes) throw std::bad_alloc();
    nodeMem_.ensure((first + n) * sizeof(Node));
    return static_cast<u32>(first);
}

u32 Store::allocNames(u32 chars) {
    const u64 first = nameCount_.fetch_add(chars, std::memory_order_relaxed);
    if (first + chars > kMaxNameChars) throw std::bad_alloc();
    nameMem_.ensure((first + chars) * sizeof(wchar_t));
    return static_cast<u32>(first);
}

void Store::publishChildren(u32 parent, u32 first, u32 n) {
    std::atomic_ref<u64>(node(parent).kids).store((static_cast<u64>(n) << 32) | first, std::memory_order_release);
}

void Store::addTotals(u32 dir, u64 size, u64 alloc, u32 files, u32 dirs, u32 newest) {
    for (u32 i = dir; i != kNone; i = node(i).parent) {
        Node& n = node(i);
        if (size) std::atomic_ref<u64>(n.size).fetch_add(size, std::memory_order_relaxed);
        if (alloc) std::atomic_ref<u64>(n.alloc).fetch_add(alloc, std::memory_order_relaxed);
        if (files) std::atomic_ref<u32>(n.files).fetch_add(files, std::memory_order_relaxed);
        if (dirs) std::atomic_ref<u32>(n.dirs).fetch_add(dirs, std::memory_order_relaxed);
        std::atomic_ref<u32> mt(n.mtime);
        u32 cur = mt.load(std::memory_order_relaxed);
        while (newest > cur && !mt.compare_exchange_weak(cur, newest, std::memory_order_relaxed)) {
        }
    }
}

void Store::subTotals(u32 dir, u64 size, u64 alloc, u32 files, u32 dirs) {
    for (u32 i = dir; i != kNone; i = node(i).parent) {
        Node& n = node(i);
        std::atomic_ref<u64>(n.size).fetch_sub(size, std::memory_order_relaxed);
        std::atomic_ref<u64>(n.alloc).fetch_sub(alloc, std::memory_order_relaxed);
        std::atomic_ref<u32>(n.files).fetch_sub(files, std::memory_order_relaxed);
        std::atomic_ref<u32>(n.dirs).fetch_sub(dirs, std::memory_order_relaxed);
    }
}

void Store::detachChildren(u32 dir) {
    publishChildren(dir, 0, 0);
    subTotals(dir, size(dir), alloc(dir), files(dir), dirs(dir));
}

void Store::removeNode(u32 i) {
    if (removed(i)) return;
    const bool dir = isDir(i);
    setFlag(i, kRemoved);
    const u32 p = node(i).parent;
    if (p == kNone) return;
    subTotals(p, size(i), alloc(i), dir ? files(i) : 1, dir ? dirs(i) + 1 : 0);
}

std::wstring Store::path(u32 i) const {
    u32 chain[1024];
    int depth = 0;
    size_t len = 0;
    for (u32 k = i; k != kNone && depth < 1024; k = node(k).parent) {
        chain[depth++] = k;
        len += node(k).nameLen + 1;
    }
    std::wstring r;
    r.reserve(len);
    while (depth--) {
        if (!r.empty() && r.back() != L'\\') r.push_back(L'\\');
        r += name(chain[depth]);
    }
    return r;
}

u32 Store::findChild(u32 dir, std::wstring_view want) const {
    const auto [first, n] = children(dir);
    for (u32 i = first; i < first + n; ++i)
        if (!removed(i) && equalsNoCase(name(i), want)) return i;
    return kNone;
}

u32 Store::findPath(std::wstring_view p) const {
    if (!count()) return kNone;
    std::wstring_view root = name(0);
    if (p.size() < root.size() || !equalsNoCase(p.substr(0, root.size()), root)) return kNone;
    p.remove_prefix(root.size());
    if (!p.empty() && p.front() != L'\\' && (root.empty() || root.back() != L'\\')) return kNone;
    u32 cur = 0;
    while (!p.empty()) {
        if (p.front() == L'\\') {
            p.remove_prefix(1);
            continue;
        }
        size_t e = p.find(L'\\');
        std::wstring_view part = p.substr(0, e);
        cur = findChild(cur, part);
        if (cur == kNone) return kNone;
        p.remove_prefix(part.size());
    }
    return cur;
}

}  // namespace dc
