#include "treemap.h"

#include <cmath>

namespace dc {

namespace {

struct Rect {
    float x, y, w, h;
};
struct Child {
    u32 node;
    double value;
};

int px(float v) { return static_cast<int>(std::lround(v)); }

class Builder {
public:
    Builder(const Store& s, Metric m, const TreemapStyle& st, Treemap& out, const Cancel& c)
        : s_(s), m_(m), st_(st), out_(out), cancel_(c) {}

    bool run(u32 root) {
        return folder(root, {0, 0, static_cast<float>(out_.width), static_cast<float>(out_.height)}, 0);
    }

private:
    void fill(Rect r, u32 color) {
        const int x0 = std::max(0, px(r.x)), y0 = std::max(0, px(r.y));
        const int x1 = std::min(out_.width, px(r.x + r.w)), y1 = std::min(out_.height, px(r.y + r.h));
        if (x1 <= x0) return;
        for (int y = y0; y < y1; ++y) std::fill_n(&out_.pixels[static_cast<size_t>(y) * out_.width + x0], x1 - x0, color);
    }

    // One-pixel gap between neighbours, then a soft light from the top left.
    void tile(Rect r, u32 color) {
        int x0 = px(r.x), y0 = px(r.y), x1 = px(r.x + r.w), y1 = px(r.y + r.h);
        if (x1 - x0 > 3) --x1;
        if (y1 - y0 > 3) --y1;
        x0 = std::max(x0, 0);
        y0 = std::max(y0, 0);
        x1 = std::min(x1, out_.width);
        y1 = std::min(y1, out_.height);
        if (x1 <= x0 || y1 <= y0) return;
        const float cr = static_cast<float>((color >> 16) & 255), cg = static_cast<float>((color >> 8) & 255),
                    cb = static_cast<float>(color & 255);
        const float iw = 1.0f / static_cast<float>(x1 - x0), ih = 1.0f / static_cast<float>(y1 - y0);
        for (int y = y0; y < y1; ++y) {
            u32* row = &out_.pixels[static_cast<size_t>(y) * out_.width];
            const float v = (static_cast<float>(y - y0) + 0.5f) * ih;
            const float base = 1.08f - 0.26f * v * v;
            for (int x = x0; x < x1; ++x) {
                const float u = (static_cast<float>(x - x0) + 0.5f) * iw;
                const float k = base - 0.12f * u * u;
                row[x] = 0xFF000000u | (static_cast<u32>(std::min(255.0f, cr * k)) << 16) |
                         (static_cast<u32>(std::min(255.0f, cg * k)) << 8) | static_cast<u32>(std::min(255.0f, cb * k));
            }
        }
    }

    bool folder(u32 dir, Rect r, int depth) {
        if (cancel_()) return false;
        std::vector<Child> kids;
        double total = 0;
        s_.forChildren(dir, [&](u32 i) {
            const u64 v = metricOf(s_, i, m_);
            if (v) {
                kids.push_back({i, static_cast<double>(v)});
                total += static_cast<double>(v);
            }
        });
        if (kids.empty()) return true;
        std::sort(kids.begin(), kids.end(),
                  [](const Child& a, const Child& b) { return a.value != b.value ? a.value > b.value : a.node < b.node; });

        // Squarify (Bruls, Huizing, van Wijk): grow a row while its worst aspect ratio improves.
        const double scale = static_cast<double>(r.w) * static_cast<double>(r.h) / total;
        size_t i = 0;
        while (i < kids.size() && r.w > 0.5f && r.h > 0.5f) {
            const double big = kids[i].value * scale;
            if (big < 1.5) {  // the rest would be dust: draw it as one block
                rest(dir, kids, i, r, depth);
                break;
            }
            const double side = std::min(r.w, r.h), side2 = side * side;
            double sum = 0, best = 1e300;
            size_t j = i;
            for (; j < kids.size(); ++j) {
                const double a = kids[j].value * scale, next = sum + a;
                const double worst = std::max(side2 * big / (next * next), next * next / (side2 * a));
                if (worst > best) break;
                best = worst;
                sum = next;
            }
            const float thick = static_cast<float>(sum / side);
            const bool column = r.w >= r.h;
            float at = 0;
            for (size_t k = i; k < j; ++k) {
                const float len = static_cast<float>(kids[k].value * scale / sum * side);
                const Rect c = column ? Rect{r.x, r.y + at, thick, len} : Rect{r.x + at, r.y, len, thick};
                at += len;
                if (!place(kids[k], c, depth)) return false;
            }
            if (column) {
                r.x += thick;
                r.w -= thick;
            } else {
                r.y += thick;
                r.h -= thick;
            }
            i = j;
        }
        return true;
    }

    void rest(u32 dir, const std::vector<Child>& kids, size_t from, Rect r, int depth) {
        double sum = 0, by[kCategories] = {};
        for (size_t k = from; k < kids.size(); ++k) {
            sum += kids[k].value;
            const u32 n = kids[k].node;
            by[static_cast<int>(s_.isDir(n) ? Category::Other : fileCategory(s_.name(n)))] += kids[k].value;
        }
        // Average colour of what is inside, toned down towards the folder colour.
        double c[3] = {};
        for (int i = 0; i < kCategories; ++i)
            for (int ch = 0; ch < 3; ++ch) c[ch] += by[i] / sum * ((st_.category[i] >> (ch * 8)) & 255);
        u32 color = 0xFF000000;
        for (int ch = 0; ch < 3; ++ch)
            color |= static_cast<u32>(c[ch] * 0.6 + ((st_.folder >> (ch * 8)) & 255) * 0.4) << (ch * 8);
        tile(r, color);
        out_.items.push_back({r.x, r.y, r.w, r.h, dir, static_cast<u16>(depth + 1), true, false, static_cast<u64>(sum),
                              static_cast<u32>(kids.size() - from)});
    }

    bool place(const Child& c, Rect r, int depth) {
        if (r.w < 1.0f && r.h < 1.0f) return true;
        const bool dir = s_.isDir(c.node);
        TreemapItem item{r.x, r.y, r.w, r.h, c.node, static_cast<u16>(depth), dir, false, static_cast<u64>(c.value)};
        if (!dir) {
            out_.items.push_back(item);
            tile(r, st_.category[static_cast<int>(fileCategory(s_.name(c.node)))]);
            return true;
        }
        const float k = st_.scale, head = std::round(st_.headerHeight * k);
        if (depth < st_.headerDepth && r.w > 64 * k && r.h > head + 24 * k) {
            item.header = true;
            out_.items.push_back(item);
            const float gap = std::max(1.0f, std::round(k)), pad = std::round(2 * k);
            fill({r.x, r.y, r.w - gap, r.h - gap}, depth % 2 ? st_.folderAlt : st_.folder);
            return folder(c.node, {r.x + pad, r.y + head, r.w - 2 * pad - gap, r.h - head - pad - gap}, depth + 1);
        }
        out_.items.push_back(item);
        if (r.w * r.h < 6) {  // too small to show what is inside
            fill(r, st_.folderAlt);
            return true;
        }
        return folder(c.node, r, depth + 1);
    }

    const Store& s_;
    Metric m_;
    const TreemapStyle& st_;
    Treemap& out_;
    const Cancel& cancel_;
};

}  // namespace

const TreemapItem* Treemap::hit(float x, float y) const {
    const TreemapItem* best = nullptr;
    for (const auto& i : items)
        if (x >= i.x && y >= i.y && x < i.x + i.w && y < i.y + i.h && (!best || i.depth >= best->depth)) best = &i;
    return best;
}

const TreemapItem* Treemap::find(u32 node) const {
    for (const auto& i : items)
        if (i.node == node) return &i;
    return nullptr;
}

bool buildTreemap(const Store& s, u32 root, Metric metric, int width, int height, const TreemapStyle& style, Treemap& out,
                  const Cancel& cancel) {
    out.width = std::clamp(width, 1, 16384);
    out.height = std::clamp(height, 1, 16384);
    out.root = root;
    out.items.clear();
    out.pixels.assign(static_cast<size_t>(out.width) * out.height, style.background);
    if (!s.isDir(root)) return true;
    return Builder(s, metric, style, out, cancel).run(root);
}

}  // namespace dc
