// Shared helpers: formatting, paths, wildcard matching.
#pragma once
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace dc {

using u8 = uint8_t;
using u16 = uint16_t;
using u32 = uint32_t;
using u64 = uint64_t;
using i64 = int64_t;

constexpr u32 kNone = 0xFFFFFFFFu;

enum class Unit { Auto, Bytes, KB, MB, GB, TB };

std::wstring formatSize(u64 bytes, Unit unit = Unit::Auto);
std::wstring formatDelta(i64 bytes, Unit unit = Unit::Auto);
std::wstring formatCount(u64 n);                  // 1,234,567
std::wstring formatPercent(double fraction);      // 12.3 %
std::wstring formatDate(u32 unixSeconds, bool withTime = true);  // local time
std::wstring formatDuration(double seconds);

u32 fileTimeToUnix(u64 fileTime);                 // clamps to [0, 2^32)
u32 unixNow();

std::wstring toLower(std::wstring_view s);
wchar_t lowerChar(wchar_t c);                     // fast ASCII path, locale-free otherwise
int compareNoCase(std::wstring_view a, std::wstring_view b);  // Explorer-like natural order
bool equalsNoCase(std::wstring_view a, std::wstring_view b);

// '*' and '?' wildcards, case-insensitive, whole-string match.
bool wildcardMatch(std::wstring_view pattern, std::wstring_view text);
// Case-insensitive substring. `needleLower` must already be lower case.
bool containsNoCase(std::wstring_view text, std::wstring_view needleLower);

std::wstring_view extensionOf(std::wstring_view fileName);   // without the dot, may be empty
std::wstring joinPath(std::wstring_view dir, std::wstring_view name);
std::wstring normalizeRoot(std::wstring path);    // trims quotes, makes absolute, "C:" -> "C:\"
std::wstring longPath(std::wstring_view path);    // adds \\?\ so paths over MAX_PATH work
std::vector<std::wstring> splitList(std::wstring_view s, wchar_t sep = L';');

std::string toUtf8(std::wstring_view s);
std::wstring fromUtf8(std::string_view s);

struct HandleCloser {
    void operator()(HANDLE h) const noexcept {
        if (h && h != INVALID_HANDLE_VALUE) CloseHandle(h);
    }
};
using UniqueHandle = std::unique_ptr<void, HandleCloser>;

}  // namespace dc
