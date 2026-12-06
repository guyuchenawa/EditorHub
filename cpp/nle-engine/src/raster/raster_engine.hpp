#pragma once

#include "nle_engine_c_api.h"
#include "processing/color_processing.hpp"
#include "raster/brush_engine.hpp"
#include "raster/selection_engine.hpp"
#include "raster/tile_store.hpp"

#include <array>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

namespace nle::raster {

/**
 * Copy-on-Write (CoW) sparse 256x256 tile layer with optional sparse 8-bit layer mask,
 * nested group parent_id, clipping mask, locks, and non-destructive adjustment/fill/text state.
 */
struct SparseLayer {
    uint32_t id = 0;
    uint32_t parent_id = 0;
    NleRasterLayerKind kind = NLE_RASTER_LAYER_RASTER;
    std::string name;
    bool visible = true;
    float opacity = 1.0f;
    float fill_opacity = 1.0f;
    NleRasterBlendMode blend_mode = NLE_RASTER_BLEND_NORMAL;
    bool has_mask = false;
    bool clip_to_below = false;
    bool lock_transparent = false;
    bool lock_position = false;
    bool lock_all = false;
    bool has_adjustment = false;
    NleRasterAdjustmentKind adjustment_kind = NLE_RASTER_ADJ_BRIGHTNESS_CONTRAST;
    NleRasterAdjustmentParams adjustment{};
    std::array<uint8_t, 4> solid_rgba{0, 0, 0, 255};
    std::string text_utf8;
    float text_font_size = 24.0f;
    float text_pos_x = 16.0f;
    float text_pos_y = 32.0f;
    std::unordered_map<TileCoord, std::shared_ptr<RgbaTile>, TileCoordHash> tiles;
    std::unordered_map<TileCoord, std::shared_ptr<MaskTile>, TileCoordHash> mask_tiles;

    RgbaTile& ensure_unique_tile(TileCoord coord);
    MaskTile& ensure_unique_mask_tile(TileCoord coord, uint8_t default_alpha = 255);
};

struct HistoryEntry {
    std::string label;
    uint32_t width = 0;
    uint32_t height = 0;
    std::vector<SparseLayer> layers;
};

/**
 * Photoshop-class C++20 256x256 CoW Sparse Tile Document:
 * - Multi-layer tree (Raster, Group, Solid/Gradient Fill, Text, Non-Destructive Adjustment)
 * - 12 standard blend modes, layer masks & clipping masks
 * - 100-step named CoW history timeline
 * - Dirty-rect partial compositing + 256-bin RGB/Luma histogram
 * - Multi-format image export (PNG/JPG/BMP/TGA/PSD)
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
        current_history_label_ = "Imported";
        next_layer_id_ = 1;
        dirty_.include_all(width_, height_);
    }
    uint32_t allocate_layer_id() noexcept { return next_layer_id_++; }

    uint32_t add_layer(const std::string& name);
    NleStatus add_layer_ex(
        const std::string& name,
        NleRasterLayerKind kind,
        uint32_t parent_id,
        uint32_t& out_index
    );
    NleStatus remove_layer(uint32_t layer_index);
    NleStatus set_layer_props(
        uint32_t layer_index,
        bool visible,
        float opacity,
        NleRasterBlendMode blend_mode
    );
    NleStatus set_layer_ext(
        uint32_t layer_index,
        bool visible,
        float opacity,
        float fill_opacity,
        NleRasterBlendMode blend_mode,
        bool clip_to_below,
        bool lock_transparent,
        bool lock_position,
        bool lock_all
    );
    NleStatus get_layer_info(uint32_t layer_index, NleRasterLayerInfo& out_info) const;
    NleStatus get_layer_ext_info(uint32_t layer_index, NleRasterLayerExtInfo& out_info) const;
    NleStatus fill_layer_solid(uint32_t layer_index, uint8_t r, uint8_t g, uint8_t b, uint8_t a);

    NleStatus set_adjustment(
        uint32_t layer_index,
        NleRasterAdjustmentKind kind,
        const NleRasterAdjustmentParams& params
    );
    NleStatus set_solid_fill(uint32_t layer_index, uint8_t r, uint8_t g, uint8_t b, uint8_t a);
    NleStatus set_gradient_fill(
        uint32_t layer_index,
        uint8_t r0, uint8_t g0, uint8_t b0, uint8_t a0,
        uint8_t r1, uint8_t g1, uint8_t b1, uint8_t a1,
        bool radial
    );
    NleStatus set_text_layer(
        uint32_t layer_index,
        const std::string& text_utf8,
        float font_size_px,
        float pos_x,
        float pos_y,
        uint8_t r, uint8_t g, uint8_t b, uint8_t a
    );
    NleStatus add_mask(uint32_t layer_index, bool default_white);
    NleStatus remove_mask(uint32_t layer_index);

    /** Named CoW snapshot management (O(layers * tile_ptrs) shallow shared_ptr copy). */
    void push_undo_snapshot(const std::string& label = "Edit");
    bool undo();
    bool redo();
    size_t history_count() const noexcept { return undo_stack_.size() + 1; }
    size_t history_cursor() const noexcept { return undo_stack_.size(); }
    std::string history_label(size_t index) const;
    NleStatus jump_to_history(size_t target_index);

    /** Legacy single-segment stroke (kept for backwards compatibility). */
    NleStatus paint_stroke(uint32_t layer_index, const NleBrushStroke& stroke);

    /** Dirty-rect tracking & partial/full compositing into contiguous RGBA8 buffer. */
    void mark_dirty(int32_t x0, int32_t y0, int32_t x1, int32_t y1) noexcept {
        dirty_.include(x0, y0, x1, y1);
    }
    void mark_all_dirty() noexcept { dirty_.include_all(width_, height_); }
    NleDirtyRect dirty_rect() const noexcept;
    NleStatus composite();
    NleStatus composite_dirty(NleDirtyRect* out_composed_rect);
    NleStatus compute_histogram(NleRasterHistogram& out_hist) const;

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

    void resize_storage(uint32_t new_w, uint32_t new_h);
    const SelectionMask& selection() const noexcept { return selection_; }
    SelectionMask& mutable_selection() noexcept { return selection_; }
    StrokeSession& mutable_stroke_session() noexcept { return stroke_session_; }

private:
    NleStatus composite_region(int32_t rx0, int32_t ry0, int32_t rx1, int32_t ry1);
    void init_history_if_empty();

    uint32_t width_ = 512;
    uint32_t height_ = 512;
    uint32_t next_layer_id_ = 1;
    std::vector<SparseLayer> layers_;
    std::vector<HistoryEntry> undo_stack_;
    std::vector<HistoryEntry> redo_stack_;
    std::string current_history_label_ = "Initial Canvas";
    DirtyRect dirty_;
    SelectionMask selection_;
    StrokeSession stroke_session_;
    std::vector<uint8_t> composite_rgba_;
};

} // namespace nle::raster
