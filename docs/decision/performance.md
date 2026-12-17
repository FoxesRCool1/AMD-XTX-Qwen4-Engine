# XTX timing ledger

All builds used the same local XTX, single server, high clocks, Q8 KV, 131,072 context and frozen client. Values are five-seed medians per workload, except memory columns which show the highest recorded sample across cold and warm passes. The host n-gram table could not be locked under the shell memlock limit. Desktop use and CPU load were not held constant. No rental comparison or speedup claim is implied.

Ref is the original executable, plain the default rebuild, disabled and shadow the same Blink-enabled build in different modes. Chunk records the effective prefill setting after model admission. The last automatic reference changed chunk size. Its timings cannot serve as a direct counterpoint to the earlier automatic candidates. The second series fixes that parameter. Cold and warm trials each include a separate warmup outside the five measured seeds.

Output checks compare hash, prompt identity, seed, length, end reason, fresh and cached counts, drafts and accepted drafts. Timing columns use milliseconds. Decode and prefill use tokens per second. Memory uses MiB. A failed identity check omits that tag's timing and leaves the differing fields in the private summary.

## Automatic prefill

| Build | Chunk | Workload | Cold decode | Cold prefill | Cold TTFT | Warm decode | Warm cached | Warm TTFT | VRAM | GTT |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ref1 | 2048 | copy | 280.862 | 5268.263 | 255.735 | 292.141 | 1306 | 12.502 | 23445 | 430 |
| ref1 | 2048 | long | 311.511 | 5056.897 | 3864.813 | 322.314 | 19504 | 10.84 | 23450 | 1210 |
| ref1 | 2048 | reason | 300.052 | 3712.502 | 116.999 | 303.654 | 406 | 10.364 | 23432 | 1641 |
| plain1 | 2048 | copy | 301.181 | 5392.363 | 249.755 | 300.478 | 1306 | 9.871 | 23730 | 455 |
| plain1 | 2048 | long | 334.854 | 5287.456 | 3696.47 | 334.007 | 19504 | 10.391 | 23732 | 1235 |
| plain1 | 2048 | reason | 312.807 | 3805.717 | 114.213 | 313.579 | 406 | 10.035 | 23732 | 1666 |
| disabled1 | 2048 | copy | 300.785 | 5389.208 | 249.886 | 300.631 | 1306 | 10.09 | 23732 | 455 |
| disabled1 | 2048 | long | 325.564 | 5292.877 | 3692.707 | 334.088 | 19504 | 10.383 | 23732 | 1235 |
| disabled1 | 2048 | reason | 312.378 | 3815.047 | 113.952 | 299.278 | 406 | 10.0 | 23800 | 1730 |
| shadow1 | 2048 | copy | 301.91 | 5296.028 | 254.201 | 298.651 | 1306 | 10.179 | 23723 | 445 |
| shadow1 | 2048 | long | 333.838 | 5194.408 | 3762.629 | 331.802 | 19504 | 10.436 | 23775 | 1225 |
| shadow1 | 2048 | reason | 310.426 | 3777.814 | 115.099 | 310.951 | 406 | 10.079 | 23735 | 1652 |
| shadow2 | 2048 | copy | 298.767 | 5284.913 | 254.986 | 294.984 | 1306 | 9.996 | 23788 | 456 |
| shadow2 | 2048 | long | 331.822 | 5138.523 | 3803.447 | 333.909 | 19504 | 10.598 | 23713 | 1234 |
| shadow2 | 2048 | reason | 310.135 | 3781.489 | 115.017 | 313.868 | 406 | 10.001 | 23707 | 1664 |
| disabled2 | 2048 | copy | 298.748 | 5302.16 | 253.837 | 297.913 | 1306 | 9.939 | 23859 | 451 |
| disabled2 | 2048 | long | 332.918 | 5068.987 | 3855.567 | 331.065 | 19504 | 10.477 | 23786 | 1228 |
| disabled2 | 2048 | reason | 309.568 | 3786.996 | 114.816 | 310.732 | 406 | 10.119 | 23856 | 1662 |
| plain2 | 2048 | copy | 296.745 | 5242.242 | 256.786 | 293.36 | 1306 | 10.059 | 23932 | 492 |
| plain2 | 2048 | long | 307.363 | 5005.787 | 3904.576 | 321.979 | 19504 | 10.549 | 24155 | 1318 |
| plain2 | 2048 | reason | 297.324 | 3625.464 | 119.79 | 308.589 | 406 | 10.134 | 23922 | 1693 |
| ref2 | 1024 | copy | 298.456 | 4459.602 | 300.506 | 300.139 | 1306 | 9.837 | 23735 | 473 |
| ref2 | 1024 | long | 334.169 | 4724.961 | 4135.599 | 333.31 | 19504 | 10.358 | 23746 | 1245 |
| ref2 | 1024 | reason | 311.535 | 3805.645 | 114.238 | 311.286 | 406 | 9.798 | 23643 | 1675 |

## Fixed 1,024-token prefill

| Build | Chunk | Workload | Cold decode | Cold prefill | Cold TTFT | Warm decode | Warm cached | Warm TTFT | VRAM | GTT |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ref3 | 1024 | copy | 298.479 | 4483.569 | 298.82 | 300.687 | 1306 | 9.856 | 23629 | 464 |
| ref3 | 1024 | long | 331.081 | 4717.564 | 4142.071 | 329.252 | 19504 | 10.371 | 23630 | 1243 |
| ref3 | 1024 | reason | 312.781 | 3809.882 | 114.099 | 313.639 | 406 | 9.814 | 23630 | 1675 |
| plain3 | 1024 | copy | 300.993 | 4512.017 | 297.132 | 300.139 | 1306 | 9.848 | 23629 | 462 |
| plain3 | 1024 | long | 330.026 | 4760.433 | 4104.835 | 333.617 | 19504 | 10.415 | 23630 | 1241 |
| plain3 | 1024 | reason | 312.559 | 3819.052 | 113.837 | 313.563 | 406 | 9.769 | 23630 | 1673 |
| disabled3 | 1024 | copy | 301.084 | 4527.905 | 295.993 | 299.92 | 1306 | 9.878 | 23629 | 462 |
| disabled3 | 1024 | long | 334.146 | 4760.679 | 4104.687 | 333.806 | 19504 | 10.395 | 23630 | 1241 |
| disabled3 | 1024 | reason | 312.999 | 3815.26 | 113.919 | 313.144 | 406 | 10.028 | 23630 | 1673 |
| shadow3 | 1024 | copy | 301.202 | 4524.011 | 296.256 | 298.974 | 1306 | 10.046 | 23634 | 464 |
| shadow3 | 1024 | long | 319.365 | 4708.113 | 4150.435 | 324.417 | 19504 | 10.52 | 23634 | 1270 |
| shadow3 | 1024 | reason | 312.478 | 3812.576 | 113.987 | 309.992 | 406 | 10.172 | 23634 | 1675 |
| ref4 | 1024 | copy | 296.279 | 4449.292 | 301.139 | 298.5 | 1306 | 9.957 | 23754 | 480 |
| ref4 | 1024 | long | 322.58 | 4572.052 | 4273.777 | 331.294 | 19504 | 10.433 | 23563 | 1260 |
| ref4 | 1024 | reason | 310.682 | 3798.544 | 114.513 | 311.393 | 406 | 10.106 | 23590 | 1721 |
| shadow4 | 1024 | copy | 297.369 | 4481.552 | 299.001 | 295.443 | 1306 | 9.951 | 23540 | 455 |
| shadow4 | 1024 | long | 331.171 | 4641.713 | 4209.658 | 328.264 | 19504 | 10.519 | 23541 | 1234 |
| shadow4 | 1024 | reason | 307.722 | 3760.155 | 115.834 | 308.892 | 406 | 10.116 | 23492 | 1666 |
| disabled4 | 1024 | copy | 295.924 | 4439.862 | 301.974 | 294.255 | 1306 | 9.957 | 23635 | 466 |
| disabled4 | 1024 | long | 328.747 | 4589.629 | 4257.868 | 326.842 | 19504 | 10.474 | 23483 | 1238 |
| disabled4 | 1024 | reason | 305.68 | 3750.946 | 116.153 | 307.33 | 406 | 9.921 | 23420 | 1670 |
| plain4 | 1024 | copy | 298.459 | 4446.525 | 301.382 | 296.528 | 1306 | 10.004 | 23431 | 448 |
| plain4 | 1024 | long | 330.805 | 4636.416 | 4214.553 | 329.452 | 19504 | 10.242 | 23431 | 1228 |
| plain4 | 1024 | reason | 307.642 | 3768.546 | 115.426 | 309.331 | 406 | 9.771 | 23402 | 1660 |
| ref5 | 1024 | copy | 295.808 | 4425.609 | 302.888 | 295.976 | 1306 | 9.93 | 23400 | 444 |
| ref5 | 1024 | long | 329.088 | 4604.864 | 4243.448 | 327.262 | 19504 | 10.373 | 23400 | 1224 |
| ref5 | 1024 | reason | 307.833 | 3757.157 | 115.778 | 308.277 | 406 | 9.919 | 23400 | 1656 |

## Direction by adjacent reference

The cold comparison below uses the original first reference for all automatic 2,048-token candidates. The first fixed block uses ref3 and the reverse fixed block uses ref5. A minus sign on throughput or a plus sign on time is a regression. The central ref4 measurement provides a drift check. Every metric stays separate.

| Build | Against | Workload | Decode Δ | Prefill Δ | Cold TTFT Δ | Warm TTFT Δ |
| --- | --- | --- | --- | --- | --- | --- |
| plain1 | ref1 | copy | +7.23% | +2.36% | -2.34% | -21.04% |
| plain1 | ref1 | long | +7.49% | +4.56% | -4.36% | -4.14% |
| plain1 | ref1 | reason | +4.25% | +2.51% | -2.38% | -3.17% |
| disabled1 | ref1 | copy | +7.09% | +2.30% | -2.29% | -19.29% |
| disabled1 | ref1 | long | +4.51% | +4.67% | -4.45% | -4.22% |
| disabled1 | ref1 | reason | +4.11% | +2.76% | -2.60% | -3.51% |
| shadow1 | ref1 | copy | +7.49% | +0.53% | -0.60% | -18.58% |
| shadow1 | ref1 | long | +7.17% | +2.72% | -2.64% | -3.73% |
| shadow1 | ref1 | reason | +3.46% | +1.76% | -1.62% | -2.75% |
| shadow2 | ref1 | copy | +6.38% | +0.32% | -0.29% | -20.04% |
| shadow2 | ref1 | long | +6.52% | +1.61% | -1.59% | -2.23% |
| shadow2 | ref1 | reason | +3.36% | +1.86% | -1.69% | -3.50% |
| disabled2 | ref1 | copy | +6.37% | +0.64% | -0.74% | -20.50% |
| disabled2 | ref1 | long | +6.87% | +0.24% | -0.24% | -3.35% |
| disabled2 | ref1 | reason | +3.17% | +2.01% | -1.87% | -2.36% |
| plain2 | ref1 | copy | +5.66% | -0.49% | +0.41% | -19.54% |
| plain2 | ref1 | long | -1.33% | -1.01% | +1.03% | -2.68% |
| plain2 | ref1 | reason | -0.91% | -2.34% | +2.39% | -2.22% |
| plain3 | ref3 | copy | +0.84% | +0.63% | -0.56% | -0.08% |
| plain3 | ref3 | long | -0.32% | +0.91% | -0.90% | +0.42% |
| plain3 | ref3 | reason | -0.07% | +0.24% | -0.23% | -0.46% |
| disabled3 | ref3 | copy | +0.87% | +0.99% | -0.95% | +0.22% |
| disabled3 | ref3 | long | +0.93% | +0.91% | -0.90% | +0.23% |
| disabled3 | ref3 | reason | +0.07% | +0.14% | -0.16% | +2.18% |
| shadow3 | ref3 | copy | +0.91% | +0.90% | -0.86% | +1.93% |
| shadow3 | ref3 | long | -3.54% | -0.20% | +0.20% | +1.44% |
| shadow3 | ref3 | reason | -0.10% | +0.07% | -0.10% | +3.65% |
| ref4 | ref3 | copy | -0.74% | -0.76% | +0.78% | +1.02% |
| ref4 | ref3 | long | -2.57% | -3.08% | +3.18% | +0.60% |
| ref4 | ref3 | reason | -0.67% | -0.30% | +0.36% | +2.98% |
| shadow4 | ref5 | copy | +0.53% | +1.26% | -1.28% | +0.21% |
| shadow4 | ref5 | long | +0.63% | +0.80% | -0.80% | +1.41% |
| shadow4 | ref5 | reason | -0.04% | +0.08% | +0.05% | +1.99% |
| disabled4 | ref5 | copy | +0.04% | +0.32% | -0.30% | +0.27% |
| disabled4 | ref5 | long | -0.10% | -0.33% | +0.34% | +0.97% |
| disabled4 | ref5 | reason | -0.70% | -0.17% | +0.32% | +0.02% |
| plain4 | ref5 | copy | +0.90% | +0.47% | -0.50% | +0.75% |
| plain4 | ref5 | long | +0.52% | +0.69% | -0.68% | -1.26% |
| plain4 | ref5 | reason | -0.06% | +0.30% | -0.30% | -1.49% |
| ref4 | ref5 | copy | +0.16% | +0.54% | -0.58% | +0.27% |
| ref4 | ref5 | long | -1.98% | -0.71% | +0.71% | +0.58% |
| ref4 | ref5 | reason | +0.93% | +1.10% | -1.09% | +1.89% |
