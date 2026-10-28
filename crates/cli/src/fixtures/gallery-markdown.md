# 渲染画廊 fixture：markdown 全结构样本（include_str! 装载；业主 2026-10-28）。
# 这是**渲染数据**不是界面文案（i18n 棘轮扫描面外，与 golden 资产同形态）——
# CJK 样本本身就是要被人眼验证的渲染类（折行 / 表格对齐 / 宽字符列宽）。
# 哨兵词 GALLERY-* 供 e2e 机械断言；勿改动（画廊节锚点 + e2e 断言依赖）。

# 渲染画廊

一段**加粗**、*斜体*、~~删除线~~与`行内码`混排的正文，后跟一个长链接 [GALLERY-LINK](https://example.com/gallery)。

- GALLERY-LIST-1
- GALLERY-LIST-2
- GALLERY-LIST-3

| 列 A | 列 B |
| ---- | ---- |
| GALLERY-TBL | 画廊表 |

```rust
fn gallery() { /* GALLERY-FENCE */ }
```

> GALLERY-QUOTE：引用一行

---

画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画画
