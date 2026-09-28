#!/usr/bin/env bash
# #2-T2：统计库——median / P90(nearest-rank)。被 measure.sh 与 measure.test.sh source。
# 输入：stdin 一列数（每行一个）；输出：单值。
# P90 口径（TC-AC2-3）：nearest-rank = 第 ceil(0.9n) 小（1-based）。

stats_median() {
  sort -g | awk '{a[NR]=$1} END {if (NR==0) exit 1; if (NR%2) printf "%.6f\n", a[(NR+1)/2]; else printf "%.6f\n", (a[NR/2]+a[NR/2+1])/2}'
}

stats_p90() {
  sort -g | awk '{a[NR]=$1} END {if (NR==0) exit 1; r=int(0.9*NR); if (r < 0.9*NR) r++; if (r<1) r=1; printf "%.6f\n", a[r]}'
}
