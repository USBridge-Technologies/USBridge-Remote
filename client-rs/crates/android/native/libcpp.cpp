// Skia comes built with a newer libc++ than NDK 29 has, which asks for this.
// Weak: an NDK that has it goes first. What it returns is never kept or sent.

#include <cstddef>
#include <cstdint>
#include <cstring>

namespace std {
inline namespace __ndk1 {

__attribute__((weak)) size_t __hash_memory(const void *memory, size_t size) noexcept {
    const auto *bytes = static_cast<const unsigned char *>(memory);
    uint64_t hash = 0x9E3779B97F4A7C15u ^ size;
    while (size > 0) {
        uint64_t part = 0;
        const size_t length = size < sizeof(part) ? size : sizeof(part);
        memcpy(&part, bytes, length);
        hash = (hash ^ part) * 0xFF51AFD7ED558CCDu;
        hash ^= hash >> 32;
        bytes += length;
        size -= length;
    }
    return static_cast<size_t>(hash);
}

} // namespace __ndk1
} // namespace std
