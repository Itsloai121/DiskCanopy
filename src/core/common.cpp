#include "common.h"



#include <cmath>
#include <cstdio>
#include <cwchar>

#pragma comment(lib, "user32.lib")

namespace dc {

static std::wstring printNumber(double v, int decimals) {
    wchar_t buf[64];
    swprintf(buf, 64, L"%.*f", decimals, v);
    return buf;
}

std::wstring formatCount(u64 n) {
    wchar_t tmp[32];
    int len = swprintf(tmp, 32, L"%llu", static_cast<unsigned long long>(n));
    std::wstring out;
    out.reserve(len + len / 3);
    for (int i = 0; i < len; ++i) {
        if (i && (len - i) % 3 == 0) out.push_back(L',');
        out.push_back(tmp[i]);
    }
    return out;
}

static std::wstring withThousands(double v, int decimals) {
    std::wstring s = printNumber(v, decimals);
    size_t dot = s.find(L'.');
    std::wstring frac = dot == std::wstring::npos ? L"" : s.substr(dot);
    std::wstring whole = dot == std::wstring::npos ? s : s.substr(0, dot);
    return formatCount(wcstoull(whole.c_str(), nullptr, 10)) + frac;
}

std::wstring formatSize(u64 bytes, Unit unit) {
    constexpr double K = 1024.0;
    const double b = static_cast<double>(bytes);
    switch (unit) {
        case Unit::Bytes: return formatCount(bytes) + L" B";
        case Unit::KB: return withThousands(b / K, 1) + L" KB";
        case Unit::MB: return withThousands(b / (K * K), 1) + L" MB";
        case Unit::GB: return withThousands(b / (K * K * K), 2) + L" GB";
        case Unit::TB: return withThousands(b / (K * K * K * K), 3) + L" TB";
        default: break;
    }
    if (bytes < 1024) return formatCount(bytes) + L" B";
    static const wchar_t* names[] = {L"KB", L"MB", L"GB", L"TB", L"PB", L"EB"};
    double v = b / K;
    int i = 0;
    // 1023.95 would print as "1024.0", so step up slightly early.
    while (v >= 1023.95 && i < 5) {
        v /= K;
        ++i;
    }
    return printNumber(v, 1) + L" " + names[i];
}

std::wstring formatDelta(i64 bytes, Unit unit) {
    if (bytes == 0) return L"0 B";
    const u64 mag = bytes < 0 ? u64(0) - static_cast<u64>(bytes) : static_cast<u64>(bytes);
    return (bytes < 0 ? L"\u2212" : L"+") + formatSize(mag, unit);
}

std::wstring formatPercent(double f) {
    if (!(f >= 0)) f = 0;
    return printNumber(f * 100.0, 1) + L" %";
}

std::wstring formatDate(u32 t, bool withTime) {
    if (t == 0) return L"";
    u64 ft = (static_cast<u64>(t) + 11644473600ull) * 10000000ull;
    FILETIME f{static_cast<DWORD>(ft), static_cast<DWORD>(ft >> 32)};
    SYSTEMTIME utc, loc;
    if (!FileTimeToSystemTime(&f, &utc) || !SystemTimeToTzSpecificLocalTime(nullptr, &utc, &loc)) return L"";
    wchar_t buf[40];
    if (withTime)
        swprintf(buf, 40, L"%04u-%02u-%02u %02u:%02u", loc.wYear, loc.wMonth, loc.wDay, loc.wHour, loc.wMinute);
    else
        swprintf(buf, 40, L"%04u-%02u-%02u", loc.wYear, loc.wMonth, loc.wDay);
    return buf;
}

std::wstring formatDuration(double s) {
    if (s < 60) return printNumber(s, s < 10 ? 2 : 1) + L" s";
    const int total = static_cast<int>(s);
    return std::to_wstring(total / 60) + L" min " + std::to_wstring(total % 60) + L" s";
}

u32 fileTimeToUnix(u64 ft) {
    constexpr u64 epoch = 116444736000000000ull;
    if (ft <= epoch) return 0;
    u64 s = (ft - epoch) / 10000000ull;
    return s > 0xFFFFFFFEull ? 0xFFFFFFFEu : static_cast<u32>(s);
}

u32 unixNow() {
    FILETIME f;
    GetSystemTimeAsFileTime(&f);
    return fileTimeToUnix((static_cast<u64>(f.dwHighDateTime) << 32) | f.dwLowDateTime);
}

wchar_t lowerChar(wchar_t c) {
    if (c < 128) return (c >= L'A' && c <= L'Z') ? static_cast<wchar_t>(c + 32) : c;
    return static_cast<wchar_t>(reinterpret_cast<uintptr_t>(
        CharLowerW(reinterpret_cast<LPWSTR>(static_cast<uintptr_t>(c)))));
}

std::wstring toLower(std::wstring_view s) {
    std::wstring r(s);
    for (auto& c : r) c = lowerChar(c);
    return r;
}

int compareNoCase(std::wstring_view a, std::wstring_view b) {
    // Natural order: digit runs compare by value, everything else case-insensitively.
    size_t i = 0, j = 0;
    auto digit = [](wchar_t c) { return c >= L'0' && c <= L'9'; };
    while (i < a.size() && j < b.size()) {
        if (digit(a[i]) && digit(b[j])) {
            size_t i0 = i, j0 = j;
            while (i0 < a.size() && a[i0] == L'0') ++i0;
            while (j0 < b.size() && b[j0] == L'0') ++j0;
            size_t i1 = i0, j1 = j0;
            while (i1 < a.size() && digit(a[i1])) ++i1;
            while (j1 < b.size() && digit(b[j1])) ++j1;
            if (i1 - i0 != j1 - j0) return (i1 - i0) < (j1 - j0) ? -1 : 1;
            for (; i0 < i1; ++i0, ++j0)
                if (a[i0] != b[j0]) return a[i0] < b[j0] ? -1 : 1;
            i = i1;
            j = j1;
        } else {
            wchar_t x = lowerChar(a[i]), y = lowerChar(b[j]);
            if (x != y) return x < y ? -1 : 1;
            ++i;
            ++j;
        }
    }
    if (i < a.size()) return 1;
    if (j < b.size()) return -1;
    return 0;
}

bool equalsNoCase(std::wstring_view a, std::wstring_view b) {
    if (a.size() != b.size()) return false;
    for (size_t i = 0; i < a.size(); ++i)
        if (lowerChar(a[i]) != lowerChar(b[i])) return false;
    return true;
}

bool wildcardMatch(std::wstring_view p, std::wstring_view t) {
    size_t pi = 0, ti = 0, star = std::wstring_view::npos, mark = 0;
    while (ti < t.size()) {
        if (pi < p.size() && p[pi] == L'*') {
            star = pi++;
            mark = ti;
        } else if (pi < p.size() && (p[pi] == L'?' || lowerChar(p[pi]) == lowerChar(t[ti]))) {
            ++pi;
            ++ti;
        } else if (star != std::wstring_view::npos) {
            pi = star + 1;
            ti = ++mark;
        } else {
            return false;
        }
    }
    while (pi < p.size() && p[pi] == L'*') ++pi;
    return pi == p.size();
}

bool containsNoCase(std::wstring_view text, std::wstring_view needle) {
    if (needle.empty()) return true;
    if (needle.size() > text.size()) return false;
    const size_t last = text.size() - needle.size();
    for (size_t i = 0; i <= last; ++i) {
        if (lowerChar(text[i]) != needle[0]) continue;
        size_t k = 1;
        while (k < needle.size() && lowerChar(text[i + k]) == needle[k]) ++k;
        if (k == needle.size()) return true;
    }
    return false;
}

std::wstring_view extensionOf(std::wstring_view n) {
    size_t dot = n.rfind(L'.');
    if (dot == std::wstring_view::npos || dot == 0 || dot + 1 == n.size()) return {};
    std::wstring_view e = n.substr(dot + 1);
    if (e.size() > 24 || e.find(L' ') != std::wstring_view::npos) return {};
    return e;
}

std::wstring joinPath(std::wstring_view d, std::wstring_view n) {
    std::wstring r;
    r.reserve(d.size() + n.size() + 1);
    r = d;
    if (!r.empty() && r.back() != L'\\') r.push_back(L'\\');
    r += n;
    return r;
}

std::wstring normalizeRoot(std::wstring p) {
    auto trim = [](wchar_t c) { return c == L'"' || c == L' ' || c == L'\t'; };
    while (!p.empty() && trim(p.back())) p.pop_back();
    while (!p.empty() && trim(p.front())) p.erase(p.begin());
    if (p.empty()) return p;
    for (auto& c : p)
        if (c == L'/') c = L'\\';
    if (p.rfind(L"\\\\?\\UNC\\", 0) == 0) p = L"\\\\" + p.substr(8);
    else if (p.rfind(L"\\\\?\\", 0) == 0) p = p.substr(4);
    if (p.size() == 2 && p[1] == L':') p += L'\\';
    DWORD n = GetFullPathNameW(p.c_str(), 0, nullptr, nullptr);
    if (n) {
        std::wstring full(n, L'\0');
        DWORD m = GetFullPathNameW(p.c_str(), n, full.data(), nullptr);
        if (m && m < n) {
            full.resize(m);
            p = full;
        }
    }
    while (p.size() > 3 && p.back() == L'\\') p.pop_back();
    if (p.size() >= 2 && p[1] == L':') p[0] = static_cast<wchar_t>(towupper(p[0]));
    return p;
}

std::wstring longPath(std::wstring_view p) {
    if (p.rfind(L"\\\\?\\", 0) == 0) return std::wstring(p);
    if (p.rfind(L"\\\\", 0) == 0) return L"\\\\?\\UNC\\" + std::wstring(p.substr(2));
    return L"\\\\?\\" + std::wstring(p);
}

std::vector<std::wstring> splitList(std::wstring_view s, wchar_t sep) {
    std::vector<std::wstring> out;
    size_t i = 0;
    while (i <= s.size()) {
        size_t j = s.find(sep, i);
        if (j == std::wstring_view::npos) j = s.size();
        std::wstring_view part = s.substr(i, j - i);
        while (!part.empty() && iswspace(part.front())) part.remove_prefix(1);
        while (!part.empty() && iswspace(part.back())) part.remove_suffix(1);
        if (!part.empty()) out.emplace_back(part);
        i = j + 1;
    }
    return out;
}

std::string toUtf8(std::wstring_view s) {
    if (s.empty()) return {};
    int n = WideCharToMultiByte(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), nullptr, 0, nullptr, nullptr);
    std::string r(n, '\0');
    WideCharToMultiByte(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), r.data(), n, nullptr, nullptr);
    return r;
}

std::wstring fromUtf8(std::string_view s) {
    if (s.empty()) return {};
    int n = MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), nullptr, 0);
    std::wstring r(n, L'\0');
    MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), r.data(), n);
    return r;
}

}  // namespace dc
