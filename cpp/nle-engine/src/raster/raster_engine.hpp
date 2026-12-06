#pragma once

#include "nle_engine_c_api.h"

#include <array>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

namespace nle::raster {

constexpr uint32_t kTileSize = 256;
constexpr size_t kTileRgbaBytes = static_cast<size_t>(kTileSize) * kTileSize * 4;
constexpr size_t kTileMaskBytes = static_cast<size_t>(kTileSize) * kTileSize;

struct TileCoord {
    int32_t tx = 0;
    int32_t ty = 0;

    bool operator==(const TileCoord& o) const noexcept { return tx == o.tx && ty == o.ty; }
};

struct TileCoordHash {
    size_t operator()(const TileCoord& c) const noexcept {
        return (static_cast<size_t>(static_cast<uint32_t>(c.tx)) << 32) ^
               static_cast<size_t>(static_cast<uint32_t>(c.ty));
    }
};

struct RgbaTile {
    std::array<uint8_t, kTileRgbaBytes> pixels{};
};

struct MaskTile {
    std::array<uint8_t, kTileMaskBytes> alpha{};
    MaskTile() { alpha.fill(255); }
};

/**
 * Copy-on-Write (CoW) sparse 256x256 tile layer with optional sparse 8-bit layer mask.
 * Untouched regions allocate zero tiles; undo snapshots share unchanged tiles via shared_ptr.
 */
struct SparseLayer {
    uint32_t id = 0;
    std::string name;
    bool visible = true;
    float opacity = 1.0f;
    NleRasterBlendMode blend_mode = NLE_RASTER_BLEND_NORMAL;
    bool has_mask = false;
    std::unordered_map<TileCoord, std::shared_ptr<RgbaTile>, TileCoordHash> tiles;
    std::unordered_map<TileCoord, std::shared_ptr<MaskTile>, TileCoordHash> mask_tiles;

    RgbaTile& ensure_unique_tile(TileCoord coord);
    MaskTile& ensure_unique_mask_tile(TileCoord coord);
};

/**
 * Photoshop-class C++20 256x256 CoW Sparse Tile Document with:
 * - Multi-layer tree + blend modes + per-layer masks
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
    const std::vector<SparseLayer>& layers() const noexcept { return layers_; }
    std::vector<SparseLayer>& mutable_layers() noexcept { return layers_; }
    void reset_layers_for_import() {
        layers_.clear();
        undo_stack_.clear();
        redo_stack_.clear();
        next_layer_id_ = 1;
    }
    uint32_t allocate_layer_id() noexcept { return next_layer_id_++; }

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
    static bool has_stb_image() noexcept;
    static NleStatus import_image(const char* input_path_utf8, std::unique_ptr<RasterDocument>& out_doc);
    NleStatus adjust_layer_color(
        uint32_t layer_index,
        float brightness,
        float contrast,
        float saturation
    );
    NleStatus move_layer(uint32_t from_index, uint32_t to_index);
    NleStatus duplicate_layer(uint32_t layer_index, uint32_t& out_new_index);
    NleStatus fill_rect(
        uint32_t layer_index,
        uint32_t x,
        uint32_t y,
        uint32_t width,
        uint32_t height,
        uint8_t r,
        uint8_t g,
        uint8_t b,
        uint8_t a
    );

private:
    uint32_t width_ = 512;
    uint32_t height_ = 512;
    uint32_t next_layer_id_ = 1;
    std::vector<SparseLayer> layers_;
    std::vector<std::vector<SparseLayer>> undo_stack_;
    std::vector<std::vector<SparseLayer>> redo_stack_;
    std::vector<uint8_t> composite_rgba_;
};

} // namespace nle::raster
