#pragma once

#include "nle_engine_c_api.h"
#include "raster/tile_store.hpp"

#include <array>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <vector>

namespace nle::raster {

struct RgbaTile {
    std::array<uint8_t, kTileRgbaBytes> pixels{};
};

struct MaskTile {
    std::array<uint8_t, kTileMaskBytes> alpha{};
    MaskTile() { alpha.fill(255); }
};

/**
 * Raster layer backed by two 256x256 CoW TileStores (color RGBA8 + optional 8-bit mask).
 * Untouched regions allocate zero tiles; undo snapshots share unchanged tiles via shared_ptr.
 */
struct RasterLayer {
    uint32_t id = 0;
    std::string name;
    bool visible = true;
    float opacity = 1.0f;
    NleRasterBlendMode blend_mode = NLE_RASTER_BLEND_NORMAL;
    bool has_mask = false;
    TileStore<RgbaTile> color;
    TileStore<MaskTile> mask;

    RgbaTile& ensure_unique_tile(TileCoord coord) { return color.ensure_unique(coord); }

    MaskTile& ensure_unique_mask_tile(TileCoord coord) {
        has_mask = true;
        return mask.ensure_unique(coord);
    }

    size_t allocated_tile_count() const noexcept { return color.size() + mask.size(); }
};

/**
 * Photoshop-class C++20 256x256 CoW Sparse Tile Document with:
 * - Multi-layer tree + blend modes + per-layer masks (RasterLayer + TileStore)
 * - CoW undo/redo snapshot stack
 * - Soft/hard dab-interpolated brush & mask painting
 * - Zero-copy contiguous composite RGBA8 output for Video timeline preview
 * - PNG export & multi-layer Adobe PSD (8BPS v1) read/write
 */
class RasterDocument {
public:
    RasterDocument(uint32_t width, uint32_t height);

    uint32_t width() const noexcept { return width_; }
    uint32_t height() const noexcept { return height_; }
    size_t layer_count() const noexcept { return layers_.size(); }
    size_t allocated_tile_count() const noexcept;

    const RasterLayer* layer_at(uint32_t layer_index) const noexcept {
        return layer_index < layers_.size() ? &layers_[layer_index] : nullptr;
    }

    uint32_t add_layer(const std::string& name);
    NleStatus remove_layer(uint32_t layer_index);
    NleStatus set_layer_props(
        uint32_t layer_index,
        bool visible,
        float opacity,
        NleRasterBlendMode blend_mode
    );
    NleStatus get_layer_info(uint32_t layer_index, NleRasterLayerInfo& out_info) const;
    NleStatus fill_layer_solid(uint32_t layer_index, uint8_t r, uint8_t g, uint8_t b, uint8_t a);

    /** CoW snapshot management (O(layers * tile_ptrs) shallow shared_ptr copy). */
    void push_undo_snapshot();
    bool undo();
    bool redo();

    /** Dab-interpolated soft/hard circular brush stroke on color tiles or layer mask tiles. */
    NleStatus paint_stroke(uint32_t layer_index, const NleBrushStroke& stroke);

    /** Composites visible sparse layers & masks into internal contiguous RGBA8 buffer. */
    NleStatus composite();
    const uint8_t* composite_rgba_data() const noexcept { return composite_rgba_.data(); }
    size_t composite_rgba_len() const noexcept { return composite_rgba_.size(); }

    NleStatus export_png(const char* output_png_path_utf8);
    NleStatus export_psd(const char* output_psd_path_utf8);
    static NleStatus import_psd(const char* input_psd_path_utf8, std::unique_ptr<RasterDocument>& out_doc);

private:
    uint32_t width_ = 512;
    uint32_t height_ = 512;
    uint32_t next_layer_id_ = 1;
    std::vector<RasterLayer> layers_;
    std::vector<std::vector<RasterLayer>> undo_stack_;
    std::vector<std::vector<RasterLayer>> redo_stack_;
    std::vector<uint8_t> composite_rgba_;
};

} // namespace nle::raster
