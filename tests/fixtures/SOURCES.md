# Where these real Bitcoin mainnet headers come from

All files contain raw 80-byte Bitcoin block headers (hex). None are synthetic:
every one is re-verified by the test-suite (double-SHA256 under its own target),
and proof-of-work cannot be faked.

- `mainnet_0_438.txt`: blocks 0 to 438, consecutive, one header per line.
  Extracted from bitcoinj's `first-100k-blocks.dat` test fixture.
- `mainnet_singles.json`: individual blocks 169482, 227835, 227836 (consecutive pair),
  363703, 370661, 383616, 481815, 481829 (either side of the 481824 retarget).
  From bitcoinj core test resources.
- `mainnet_retarget_boundaries.txt`: `height header` for every difficulty retarget
  block from 2016 to 878976 (436 headers). From bitcoinj's
  `org.bitcoin.production.checkpoints.txt`.
- Retarget timestamps (blocks 30240/32255, 66528/68543, 0/2015) come from
  Bitcoin Core `src/test/pow_tests.cpp`.

You can check any of them on mempool.space: `https://mempool.space/block/<height>`.
