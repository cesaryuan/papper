---
csl: "comprehensive.csl"
zotero-style-id: "http://www.zotero.org/styles/elsevier-vancouver-nodoi"
numberSections: false
papperSettings:
  docxPageMargins:
    bottom: 72.0pt
    left: 90.0pt
    right: 90.0pt
    top: 72.0pt
  docxPageWidth: 595.3pt
  docxShowLineNumbers: false
  docxStyle:
    Heading 1:
      bold: false
      fontSize: 15pt
      paragraphSpacing: {after: 0pt, before: 0pt}
    Heading 2:
      bold: false
      fontSize: 14pt
      paragraphSpacing: {after: 0pt, before: 0pt}
  mathtype: true
bibliography: comprehensive.bib
---

# Comprehensive DOCX import {#comprehensive-docx-import .unnumbered}

下面是个公式

$$\sqrt{b^2-4ac}$$

这是一个行内公式：$\sqrt{a^2+b^2}$

这是一个右编号公式：

$$\mathop{\lim }\limits_{x\to \infty }$$

$$\sqrt{b^2-4ac}$$ {#eq:_Ref241620691}

对公式的引用 [@eq:_Ref241620691]

![打我的](media/image4.png){#fig:_Ref241621754 width="1.3854in" height="0.46875in" original-number="图表 2"}

对题注的引用[@fig:_Ref241621754]

![打我的d打我的](media/image5.png){#fig:_Ref241623370 width="1.8438in" height="0.59375in" original-number="Figure 1"}

对题注的引用[@fig:_Ref241623370]

参考文献：

如[@longRegionawareNeuralRadiance2026]所见

::: {#refs}
:::

# Word content {#word-content .unnumbered}

Formatting: **bold**, *italic*, [underlined]{.underline}, ~~deleted~~, H~2~O and x^2^; 中文内容与 English text.

External link: [Papper repository](https://github.com/cesaryuan/papper)

- First bullet

- Second bullet

1.  First numbered item

2.  Second numbered item

> Quoted material.

first line\
second line

Literal syntax: \*asterisk\*, \[brackets\], and \$dollar\$.

Inline code: `result = a + b`

Code block:

    result = a + b
    print(result)

## Native Word equation {#native-word-equation .unnumbered}

OMML remains a formula: $a + b = c$

# Equation layouts and references {#equation-layouts-and-references .unnumbered}

Two-column equation with a Word bookmark:

$$\sqrt{b^2-4ac}$$ {#eq:_RefConvertTwoCell}

Three-column equation without a bookmark:

$\sqrt{b^2-4ac}$ (7)

Descriptive label is preserved:

$$\sqrt{b^2-4ac}$$ {#eq:_RefConvertTextLabel} energy balance

A nonempty leading cell is ordinary table content:

+----------------------+-----------------------+----------------------+
| physical quantity    | $$\sqrt{b^2-4ac}$$    | \(8\)                |
+======================+=======================+======================+

: {width="auto" cols="138.25pt,138.3pt,138.25pt" autofit="content"}

A multirow table is not an equation layout:

+-----------------------------------+-----------------------------------+
| $$\sqrt{b^2-4ac}$$                | \(9\)                             |
+===================================+===================================+
| ordinary data row                 | must remain a table               |
+-----------------------------------+-----------------------------------+

: {width="auto" cols="207.4pt,207.4pt" autofit="content"}

References: [@eq:_RefConvertTwoCell] and [@eq:_RefConvertTextLabel]; unknown target stays a link: [unknown](#_RefConvertUnknown)

## Ordinary table {#ordinary-table .unnumbered}

+-------------------------------------------+-----------------------------------+
| Item[]{#_RefConvertOrdinaryTable .anchor} | Value                             |
+===========================================+===================================+
| Alpha                                     | 10                                |
+-------------------------------------------+-----------------------------------+
| 中文                                      | 20                                |
+-------------------------------------------+-----------------------------------+

: {width="auto" cols="207.4pt,207.4pt" autofit="content"}

Ordinary table bookmark stays a link: [Table 1](#_RefConvertOrdinaryTable)

# Figures and references {#figures-and-references .unnumbered}

![Caption bookmark with 中文.](media/image4.png){#fig:_RefConvertCaption width="1in" height="0.33835in" original-number="Figure 3"}

![Preceding bookmark.](media/image4.png){#fig:_RefConvertPreceding width="1in" height="0.33835in" original-number="Figure 4"}

An ordinary picture has no caption:

![](media/image4.png){width="1in" height="0.33835in"}

Figure references: [@fig:_RefConvertCaption] and [@fig:_RefConvertPreceding]

## Section bookmark {#section-bookmark .unnumbered}

A section link remains a link: [Section bookmark](#section-bookmark)

# Preview fallbacks {#preview-fallbacks .unnumbered}

Undecodable MathType retains its preview:

![](media/undecodable.wmf)

A preview also used as an ordinary image remains an image in both places:

![](media/shared-preview.wmf)

![](media/shared-preview.wmf)

An unrelated OLE object is not a MathType formula:

![](media/non-equation.wmf)

# Footnote {#footnote .unnumbered}

Text with a formula footnote[^1]

# 仅有WMF的公式 {#仅有wmf的公式 .unnumbered}

在本节中，$\hat{y}_i$表示预测得到的节点温度$T_i$、应力$\sigma _i$或位移$u_i$，$f_{de}$仍然为3层MLP。为了通过反向传播来训练GNN，均方误差（MSE）被用作损失函数：

$$Loss_{\text{MSE}}=\frac{1}{n}\cdot \sum\limits_{i=1}^n(y_i-\hat{y}_i)^2$$

[^1]: Footnote formula: $\sqrt{a^2+b^2}$
