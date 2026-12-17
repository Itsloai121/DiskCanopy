// Squarified treemap: layout plus a shaded bitmap, both computed off the interface thread.
#pragma once
#include "analysis.h"

namespace dc {

struct TreemapItem {
    float x, y, w, h;
    u32 node;
    u16 depth;
    bool dir;
    bool header;  // folder with a title strip
    u64 value;
    u32 tiny = 0;   // >0: stands for this many items too small to draw; node is their folder
};

struct TreemapStyle {  // colours are 0xAARRGGBB
    u32 background = 0xFF1B1F23;
    u32 folder = 0xFF2A3036;
    u32 folderAlt = 0xFF323940;
    u32 category[kCategories] = {};
    float scale = 1.0f;  // device pixels per layout unit
    float headerHeight = 18;
    int headerDepth = 3;
};

struct Treemap {
    int width = 0, height = 0;       // pixels
    std::vector<u32> pixels;         // opaque BGRA
    std::vector<TreemapItem> items;  // folders before their contents, in pixels
    u32 root = kNone;

    const TreemapItem* hit(float x, float y) const;  // deepest item under the point
    const TreemapItem* find(u32 node) const;
};

bool buildTreemap(const Store& s, u32 root, Metric metric, int width, int height, const TreemapStyle& style, Treemap& out,
                  const Cancel& cancel);

}  // namespace dc
