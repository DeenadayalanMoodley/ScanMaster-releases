<?xml version="1.0" encoding="UTF-8"?>
<!--
  Scan Master High Contrast Template
  WCAG 2.1 AAA (7:1 contrast ratio): white-on-black.
  Key rules:
  - Black background, white text
  - Yellow headings (high visibility)
  - Cyan links and accents
  - No background images, gradients, or decorative borders
  - Bold borders on tables and code blocks
  - All colour runs stripped (replaced by default white)
  - Underline preserved; italic rendered as underline instead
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
            --bg:      #000000;
            --text:    #ffffff;
            --heading: #ffff00;   /* yellow — 21:1 on black */
            --accent:  #00ffff;   /* cyan   — 21:1 on black */
            --border:  #ffffff;
            --code-bg: #111111;
          }
          * { box-sizing: border-box; }
          body {
            font-family: Arial, sans-serif;
            font-size: 13pt;
            color: var(--text);
            background: var(--bg);
            line-height: 1.6;
            margin: 1em auto;
            max-width: 900px;
            padding: 0 1em;
          }
          h1, h2, h3, h4, h5, h6 {
            color: var(--heading);
            border-bottom: 2px solid var(--heading);
            padding-bottom: 0.15em;
            margin-top: 1.4em;
          }
          h1 { font-size: 2em; }
          h2 { font-size: 1.6em; }
          h3 { font-size: 1.3em; }
          p  { margin: 0.7em 0; }
          blockquote {
            border-left: 4px solid var(--accent);
            padding-left: 1em;
            margin-left: 0;
            color: #e0e0e0;
          }
          pre, code {
            font-family: 'Courier New', monospace;
            font-size: 11pt;
            background: var(--code-bg);
            border: 2px solid var(--border);
            padding: 0.4em 0.6em;
            color: #00ff99;  /* green on black — readable for code */
          }
          img {
            max-width: 100%;
            height: auto;
            border: 3px solid var(--accent);
            filter: grayscale(30%) contrast(120%);
          }
          table { border-collapse: collapse; width: 100%; }
          td, th {
            border: 2px solid var(--border);
            padding: 0.4em 0.7em;
          }
          th { background: #111; color: var(--heading); }
          hr { border: 2px solid var(--border); margin: 2em 0; }
          a  { color: var(--accent); text-decoration: underline; }
          a:hover { color: var(--heading); }
          .page-number { color: #aaa; font-size: 0.8em; text-align: center; display: block; margin: 1em 0; }
          /* Make italic renders as underline (maintain WCAG distinction without colour) */
          em { font-style: normal; text-decoration: underline; color: #e0e0e0; }
          strong { color: #ffff88; }   /* slightly different yellow for bold */
          mark { background: var(--heading); color: var(--bg); }
        </style>
      </head>
      <body>
        <xsl:apply-templates select="doc:body/doc:page"/>
      </body>
    </html>
  </xsl:template>

  <xsl:template match="doc:page">
    <xsl:if test="position() > 1"><hr/></xsl:if>
    <span class="page-number" aria-label="Page {@number}">Page <xsl:value-of select="@number"/></span>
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
      <xsl:if test="@alt"><figcaption style="color:#aaa"><xsl:value-of select="@alt"/></figcaption></xsl:if>
    </figure>
  </xsl:template>
  <xsl:template match="doc:block[@type='break']"><hr/></xsl:template>
  <xsl:template match="doc:block"><p><xsl:apply-templates select="doc:run"/></p></xsl:template>

  <!-- Runs: drop colour/highlight overrides; keep bold/italic semantics -->
  <xsl:template match="doc:run">
    <xsl:variable name="inner">
      <xsl:choose>
        <xsl:when test="@strikethrough='true'"><s><xsl:value-of select="."/></s></xsl:when>
        <xsl:when test="@superscript='true'"><sup><xsl:value-of select="."/></sup></xsl:when>
        <xsl:when test="@subscript='true'"><sub><xsl:value-of select="."/></sub></xsl:when>
        <xsl:otherwise><xsl:value-of select="."/></xsl:otherwise>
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
