/// Bytes moved between two readings of an interface counter. macOS exposes them
/// on 32 bits: they wrap to zero every 4 GiB.
func bytesMoved(from before: UInt64, to now: UInt64) -> UInt64 {
    if now >= before { return now - before }
    let wrapped = now + (1 << 32) - min(before, 1 << 32)
    // A plausible wrap leaves a small gap; otherwise the interface was reset and
    // the gap means nothing.
    return before < 1 << 32 && wrapped < 1 << 31 ? wrapped : 0
}
