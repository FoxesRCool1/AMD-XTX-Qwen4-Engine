// Masking, RoPE and the indexer stay logical. Only Q8 K/V use this map.
uint physical_cell(uint cell, uint PIN, uint LAYER) {
    if (cell < PIN)
        return (((cell >> 11u) * 10u + LAYER) << 11u) + (cell & 2047u);
    return cell + 9u * PIN;
}
