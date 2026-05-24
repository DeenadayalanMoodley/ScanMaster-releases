<?xml version="1.0" encoding="UTF-8"?>
<!--
  Scan Master Low Vision Template
  Designed for magnification and low-vision users.
  Key rules:
  - Large base font (18pt / 1.5rem)
  - High-contrast colour scheme (near-black on white)
  - 2x line-height, generous paragraph spacing
  - Bold headings, no decorative fonts
  - Maximum text width 700px (avoids excessive line length when zoomed)
  - No background images or decorative borders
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
        <meta name="viewport" content="width=device-width, initial-scale=1"/>
        <title><xsl:value-of select="doc:meta/doc:title"/></title>
        <style>
          :root {
            --text:   #0a0a0a;
            --bg:     #ffffff;
            --accent: #003399;
            --sep:    #555555;
          }
          * { box-sizing: border-box; }
          body {
            font-family: Arial, Helvetica, sans-serif;
            font-size: 18pt;
            color: var(--text);
            background: var(--bg);
            line-height: 2;
            margin: 1.5em auto;
            max-width: 700px;
            padding: 0 1em;
          }
          h1 { font-size: 2.2em; color: var(--accent); margin-top: 1.2em; }
          h2 { font-size: 1.8em; color: var(--accent); }
          h3 { font-size: 1.5em; }
          h4, h5, h6 { font-size: 1.2em; }
          p  { margin: 0.8em 0; }
          blockquote {
            border-left: 6px solid var(--accent);
            margin-left: 0;
            padding-left: 1em;
            font-style: italic;
          }
          pre, code {
            font-family: 'Courier New', monospace;
            font-size: 16pt;
            background: #f0f0f0;
            border: 2px solid #ccc;
            padding: 0.5em;
            white-space: pre-wrap;
          }
          img { max-width: 100%; height: auto; border: 2px solid #aaa; }
          table { border-collapse: collapse; width: 100%; font-size: 16pt; }
          td, th {
            border: 2px solid var(--sep);
            padding: 0.5em 0.8em;
            text-align: left;
          }
          th { background: #dde; font-weight: bold; }
          hr { border: 3px solid var(--sep); margin: 2em 0; }
          .page-number {
            font-size: 0.8em;
            color: #555;
            text-align: center;
            display: block;
            margin: 1em 0;
          }
          a { color: var(--accent); text-decoration: underline; }
        </style>
      </head>
      <body>
        <xsl:apply-templates select="doc:body/doc:page"/>
      </body>
    </html>
  </xsl:template>

  <xsl:template match="doc:page">
    <xsl:if test="position() > 1">
      <hr/>
    </xsl:if>
    <span class="page-number" aria-label="Page {@number}">— Page <xsl:value-of select="@number"/> —</span>
    <xsl:apply-templates select="doc:block"/>
  </xsl:template>

  <xsl:template match="doc:block[@type='heading' and @level='1']"><h1><xsl:apply-templates select="doc:run"/></h1></xsl:template>
  <xsl:template match="doc:block[@type='heading' and @level='2']"><h2><xsl:apply-templates select="doc:run"/></h2></xsl:template>
  <xsl:template match="doc:block[@type='heading' and @level='3']"><h3><xsl:apply-templates select="doc:run"/></h3></xsl:template>
  <xsl:template match="doc:block[@type='heading' and @level='4']"><h4><xsl:apply-templates select="doc:run"/></h4></xsl:template>
  <xsl:template match="doc:block[@type='heading' and @level='5']"><h5><xsl:apply-templates select="doc:run"/></h5></xsl:template>
  <xsl:template match="doc:block[@type='heading']"><h6><xsl:apply-templates select="doc:run"/></h6></xsl:template>
  <xsl:template match="doc:block[@type='quote' or @style='Quote']">
    <blockquote><xsl:apply-templates select="doc:run"/></blockquote>
  </xsl:template>
  <xsl:template match="doc:block[@type='code' or @style='Code']">
    <pre><code><xsl:apply-templates select="doc:run"/></code></pre>
  </xsl:template>
  <xsl:template match="doc:block[@type='image']">
    <figure>
      <img src="{@image}" alt="{@alt}"/>
      <xsl:if test="@alt"><figcaption><xsl:value-of select="@alt"/></figcaption></xsl:if>
    </figure>
  </xsl:template>
  <xsl:template match="doc:block[@type='break']"><hr/></xsl:template>
  <xsl:template match="doc:block"><p><xsl:apply-templates select="doc:run"/></p></xsl:template>

  <!-- Runs: ignore author colour overrides; preserve bold/italic semantics -->
  <xsl:template match="doc:run">
    <xsl:call-template name="run-wrap">
      <xsl:with-param name="text" select="."/>
    </xsl:call-template>
  </xsl:template>
  <xsl:template name="run-wrap">
    <xsl:param name="text"/>
    <xsl:variable name="inner">
      <xsl:choose>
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
