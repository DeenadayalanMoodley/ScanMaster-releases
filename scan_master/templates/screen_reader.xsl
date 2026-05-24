<?xml version="1.0" encoding="UTF-8"?>
<!--
  Scan Master Screen Reader Template
  Optimised for screen reader (NVDA, JAWS, Narrator) consumption.
  Key rules:
  - Linearises tables: each cell becomes a paragraph with a "Cell:" prefix
  - Adds aria-label and role attributes throughout
  - Removes decorative elements and empty runs
  - Images always have descriptive alt text
  - No colour styling (respects system high-contrast mode)
  - EPUB epub:type attributes included for reading system hints
-->
<xsl:stylesheet version="1.0"
  xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
  xmlns:doc="https://scanmaster.app/ns/doc/2"
  exclude-result-prefixes="doc">

  <xsl:output method="html" version="5" encoding="UTF-8" indent="yes"/>

  <xsl:template match="/doc:doc">
    <html lang="{@xml:lang}">
      <head>
        <meta charset="UTF-8"/>
        <title><xsl:value-of select="doc:meta/doc:title"/></title>
        <style>
          /* Minimal — rely on OS/AT styling */
          body { font-family: inherit; font-size: 1em; margin: 1em; }
          .skip-link { position: absolute; left: -9999px; }
          .skip-link:focus { position: static; }
          .page-break { page-break-after: always; }
          figure { margin: 0; }
        </style>
      </head>
      <body>
        <a href="#main-content" class="skip-link">Skip to content</a>
        <main id="main-content" role="main">
          <xsl:apply-templates select="doc:body/doc:page"/>
        </main>
      </body>
    </html>
  </xsl:template>

  <xsl:template match="doc:page">
    <article aria-label="Page {@number}">
      <xsl:apply-templates select="doc:block"/>
    </article>
  </xsl:template>

  <!-- Headings -->
  <xsl:template match="doc:block[@type='heading' and @level='1']">
    <h1><xsl:apply-templates select="doc:run"/></h1>
  </xsl:template>
  <xsl:template match="doc:block[@type='heading' and @level='2']">
    <h2><xsl:apply-templates select="doc:run"/></h2>
  </xsl:template>
  <xsl:template match="doc:block[@type='heading' and @level='3']">
    <h3><xsl:apply-templates select="doc:run"/></h3>
  </xsl:template>
  <xsl:template match="doc:block[@type='heading' and @level='4']">
    <h4><xsl:apply-templates select="doc:run"/></h4>
  </xsl:template>
  <xsl:template match="doc:block[@type='heading' and @level='5']">
    <h5><xsl:apply-templates select="doc:run"/></h5>
  </xsl:template>
  <xsl:template match="doc:block[@type='heading']">
    <h6><xsl:apply-templates select="doc:run"/></h6>
  </xsl:template>

  <!-- Table: linearise into paragraphs -->
  <xsl:template match="doc:block[@type='table']">
    <div role="table" aria-label="Table">
      <xsl:for-each select="doc:table/doc:tr">
        <xsl:variable name="row-num" select="position()"/>
        <xsl:for-each select="doc:td">
          <p role="cell">
            <xsl:text>Row </xsl:text><xsl:value-of select="$row-num"/>
            <xsl:text>, Column </xsl:text><xsl:value-of select="position()"/>
            <xsl:text>: </xsl:text>
            <xsl:apply-templates select="doc:block/doc:run"/>
          </p>
        </xsl:for-each>
      </xsl:for-each>
    </div>
  </xsl:template>

  <!-- Images: always show alt text as visible caption -->
  <xsl:template match="doc:block[@type='image']">
    <figure>
      <img src="{@image}" alt="{@alt}" role="img"/>
      <figcaption>
        <xsl:choose>
          <xsl:when test="@alt"><xsl:value-of select="@alt"/></xsl:when>
          <xsl:otherwise>Image (no description provided)</xsl:otherwise>
        </xsl:choose>
      </figcaption>
    </figure>
  </xsl:template>

  <!-- Quote, Code -->
  <xsl:template match="doc:block[@type='quote' or @style='Quote']">
    <blockquote><xsl:apply-templates select="doc:run"/></blockquote>
  </xsl:template>
  <xsl:template match="doc:block[@type='code' or @style='Code']">
    <pre role="region" aria-label="Code"><code><xsl:apply-templates select="doc:run"/></code></pre>
  </xsl:template>

  <!-- List -->
  <xsl:template match="doc:block[@type='list']">
    <li><xsl:apply-templates select="doc:run"/></li>
  </xsl:template>

  <!-- Page break / section break: add landmark -->
  <xsl:template match="doc:block[@type='break']">
    <hr role="separator" aria-label="{@break} break"/>
  </xsl:template>

  <!-- Default paragraph -->
  <xsl:template match="doc:block">
    <p><xsl:apply-templates select="doc:run"/></p>
  </xsl:template>

  <!-- Runs: strip colour/highlight; preserve semantic markup -->
  <xsl:template match="doc:run">
    <xsl:variable name="t" select="normalize-space(.)"/>
    <xsl:if test="string-length($t) > 0">
      <xsl:call-template name="run-inline">
        <xsl:with-param name="text" select="."/>
      </xsl:call-template>
    </xsl:if>
  </xsl:template>

  <xsl:template name="run-inline">
    <xsl:param name="text"/>
    <xsl:variable name="inner">
      <xsl:choose>
        <xsl:when test="@strikethrough='true'"><s><xsl:value-of select="$text"/></s></xsl:when>
        <xsl:when test="@superscript='true'"><sup><xsl:value-of select="$text"/></sup></xsl:when>
        <xsl:when test="@subscript='true'"><sub><xsl:value-of select="$text"/></sub></xsl:when>
        <xsl:otherwise><xsl:value-of select="$text"/></xsl:otherwise>
      </xsl:choose>
    </xsl:variable>
    <xsl:variable name="u">
      <xsl:choose>
        <xsl:when test="@underline='true'"><u><xsl:copy-of select="$inner"/></u></xsl:when>
        <xsl:otherwise><xsl:copy-of select="$inner"/></xsl:otherwise>
      </xsl:choose>
    </xsl:variable>
    <xsl:variable name="em">
      <xsl:choose>
        <xsl:when test="@italic='true'"><em><xsl:copy-of select="$u"/></em></xsl:when>
        <xsl:otherwise><xsl:copy-of select="$u"/></xsl:otherwise>
      </xsl:choose>
    </xsl:variable>
    <xsl:choose>
      <xsl:when test="@bold='true'"><strong><xsl:copy-of select="$em"/></strong></xsl:when>
      <xsl:otherwise><xsl:copy-of select="$em"/></xsl:otherwise>
    </xsl:choose>
  </xsl:template>

</xsl:stylesheet>
