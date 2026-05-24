<?xml version="1.0" encoding="UTF-8"?>
<!--
  Scan Master Dyslexia-Friendly Template
  Based on dyslexia research guidelines (British Dyslexia Association):
  - Sans-serif font (Arial preferred; OpenDyslexic if available)
  - Extra letter-spacing and word-spacing
  - Pastel cream/yellow background (reduces visual stress)
  - Left-aligned text only (never justified)
  - Short paragraph lengths, generous margins
  - Headings differentiated by colour, not size alone
  - No italics (replaced by bold + underline)
  - Line height 1.5x minimum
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
          /* Try OpenDyslexic if installed; fall back to Arial */
          @font-face {
            font-family: 'OpenDyslexic';
            src: local('OpenDyslexic'), local('OpenDyslexic-Regular');
          }
          :root {
            --bg:      #fefae0;   /* warm cream */
            --text:    #1a1a1a;
            --accent:  #004080;
            --heading: #005a28;
          }
          * { box-sizing: border-box; }
          body {
            font-family: 'OpenDyslexic', Arial, sans-serif;
            font-size: 14pt;
            color: var(--text);
            background: var(--bg);
            line-height: 1.8;
            letter-spacing: 0.05em;
            word-spacing: 0.12em;
            margin: 1.5em auto;
            max-width: 700px;
            padding: 0 1.5em;
            text-align: left !important;
          }
          h1, h2, h3, h4, h5, h6 {
            font-family: 'OpenDyslexic', Arial, sans-serif;
            color: var(--heading);
            margin-top: 1.5em;
            letter-spacing: 0.03em;
          }
          h1 { font-size: 1.8em; border-bottom: 3px solid var(--heading); padding-bottom: 0.2em; }
          h2 { font-size: 1.5em; }
          h3 { font-size: 1.2em; }
          p { margin: 0.9em 0; max-width: 65ch; }
          blockquote {
            border-left: 5px solid var(--accent);
            padding-left: 1em;
            margin-left: 0;
            background: #fff8dc;
          }
          pre, code {
            font-family: 'Courier New', monospace;
            font-size: 12pt;
            background: #fff;
            border: 2px solid #ccc;
            padding: 0.4em 0.6em;
            letter-spacing: 0;
          }
          img { max-width: 100%; height: auto; border: 2px solid #bbb; }
          table { border-collapse: collapse; width: 100%; }
          td, th { border: 1px solid #aaa; padding: 0.4em 0.7em; text-align: left; }
          th { background: #d4edda; }
          hr { border: 2px solid #bbb; margin: 2em 0; }
          .page-number { font-size: 0.8em; color: #777; text-align: center; display: block; margin: 1em 0; }
          /* Remove italic — replace with underline to preserve emphasis */
          em { font-style: normal; text-decoration: underline; }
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
      <xsl:if test="@alt"><figcaption><xsl:value-of select="@alt"/></figcaption></xsl:if>
    </figure>
  </xsl:template>
  <xsl:template match="doc:block[@type='break']"><hr/></xsl:template>
  <xsl:template match="doc:block"><p><xsl:apply-templates select="doc:run"/></p></xsl:template>

  <xsl:template match="doc:run">
    <!-- Convert italic to underline (dyslexia guideline) -->
    <xsl:variable name="inner">
      <xsl:choose>
        <xsl:when test="@superscript='true'"><sup><xsl:value-of select="."/></sup></xsl:when>
        <xsl:when test="@subscript='true'"><sub><xsl:value-of select="."/></sub></xsl:when>
        <xsl:otherwise><xsl:value-of select="."/></xsl:otherwise>
      </xsl:choose>
    </xsl:variable>
    <xsl:variable name="u">
      <xsl:choose>
        <xsl:when test="@underline='true' or @italic='true'"><u><xsl:copy-of select="$inner"/></u></xsl:when>
        <xsl:otherwise><xsl:copy-of select="$inner"/></xsl:otherwise>
      </xsl:choose>
    </xsl:variable>
    <xsl:choose>
      <xsl:when test="@bold='true'"><strong><xsl:copy-of select="$u"/></strong></xsl:when>
      <xsl:otherwise><xsl:copy-of select="$u"/></xsl:otherwise>
    </xsl:choose>
  </xsl:template>

</xsl:stylesheet>
