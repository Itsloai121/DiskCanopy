#include <cstdio>
#include "core/scanner.h"
using namespace dc;
int wmain(int c, wchar_t** v) {
    ScanOptions o; if (c > 2) o.threads = _wtoi(v[2]);
    Scan s(v[1], o); s.start(); s.wait();
    auto& st = s.store();
    printf("state %d  %.2f s  files %u dirs %u  size %.2f GB alloc %.2f GB used %.2f GB denied %llu links %llu mem %llu MB\n",
        (int)s.state(), s.seconds(), st.files(0), st.dirs(0), st.size(0)/1073741824.0, st.alloc(0)/1073741824.0,
        (s.volume.total-s.volume.free)/1073741824.0, s.denied.load(), s.hardLinks.load(), st.memoryUsed()>>20);
}
