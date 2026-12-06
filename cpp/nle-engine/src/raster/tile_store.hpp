#pragma once

#include <cstddef>
#include <cstdint>
#include <memory>
#include <unordered_map>

namespace nle::raster {

/** Fixed sparse-tile edge length for the PS-class raster engine. */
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

/**
 * Sparse Copy-on-Write tile map.
 *
 * Untouched regions allocate nothing. Snapshotting a TileStore (or a RasterLayer that
 * owns one) is an O(allocated tiles) shallow copy of shared_ptr entries. Mutating a
 * tile that is still shared with a prior snapshot clones only that 256x256 tile.
 */
template <typename TileT>
class TileStore {
public:
    using Map = std::unordered_map<TileCoord, std::shared_ptr<TileT>, TileCoordHash>;

    size_t size() const noexcept { return tiles_.size(); }
    bool empty() const noexcept { return tiles_.empty(); }
    void clear() { tiles_.clear(); }

    /** Allocate or CoW-clone the tile at `coord` and return a mutable reference. */
    TileT& ensure_unique(TileCoord coord) {
        auto it = tiles_.find(coord);
        if (it == tiles_.end()) {
            auto ptr = std::make_shared<TileT>();
            auto [inserted, _] = tiles_.emplace(coord, std::move(ptr));
            return *inserted->second;
        }
        if (it->second.use_count() > 1) {
            // Copy-on-Write: clone ONLY this touched 256x256 tile
            it->second = std::make_shared<TileT>(*it->second);
        }
        return *it->second;
    }

    const TileT* get(TileCoord coord) const noexcept {
        const auto it = tiles_.find(coord);
        return it == tiles_.end() ? nullptr : it->second.get();
    }

    std::shared_ptr<TileT> shared_get(TileCoord coord) const {
        const auto it = tiles_.find(coord);
        return it == tiles_.end() ? nullptr : it->second;
    }

    /** Shared ownership count for CoW diagnostics / tests (0 if missing). */
    long use_count(TileCoord coord) const noexcept {
        const auto it = tiles_.find(coord);
        return it == tiles_.end() ? 0 : it->second.use_count();
    }

    typename Map::iterator find(TileCoord coord) { return tiles_.find(coord); }
    typename Map::const_iterator find(TileCoord coord) const { return tiles_.find(coord); }

    typename Map::iterator begin() { return tiles_.begin(); }
    typename Map::const_iterator begin() const { return tiles_.begin(); }
    typename Map::iterator end() { return tiles_.end(); }
    typename Map::const_iterator end() const { return tiles_.end(); }

private:
    Map tiles_;
};

} // namespace nle::raster
