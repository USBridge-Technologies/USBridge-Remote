# Sourced: `rust_for <target>` has cargo and rustc build for that system. A Rust
# from Homebrew or a distribution knows only its own; one of rustup's may have
# more, beside it.
rust_for() {
    local toolchain
    [ -d "$(rustc --print sysroot 2>/dev/null)/lib/rustlib/$1" ] && return
    for toolchain in "${RUSTUP_HOME:-$HOME/.rustup}"/toolchains/*; do
        if [ -d "$toolchain/lib/rustlib/$1" ]; then
            export PATH="$toolchain/bin:$PATH" RUSTC="$toolchain/bin/rustc"
            return
        fi
    done
    echo "No Rust for $1: rustup target add $1" >&2
    return 1
}
