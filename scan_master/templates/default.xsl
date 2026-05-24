<?xml version="1.0" encoding="UTF-8"?>
<!--
  Scan Master Default Template
  Transforms document.xml (Scan Master NS doc/2) to HTML5 for display.
  Standard typography: Times New Roman, normal contrast, 12pt base.
-->
<xsl:stylesheet version="1.0"
  xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
  xmlns:doc="https://scanmaster.app/ns/doc/2"
  exclude-result-prefixes="doc">

  <xsl:output method="html" version="5" encoding="UTF-8" indent="yes"/>

  <!-- ===== Document root ===== -->
  <xsl:template match="/doc:doc">
    <html lang="{@xml:lang}">
      <head>
        <meta charset="UTF-8"/>
        <meta name="viewport" content="width=device-width, initial-scale=1"/>
        <title><xsl:value-of select="doc:meta/doc:title"/></title>
        <style>
          body { font-family: 'Times New Roman', Times, serif; font-size: 12pt;
                 color: #000; background: #fff; margin: 2em auto; max-width: 800px;
                 line-height: 1.4; }
          h1 { font-size: 2em; margin-top: 1em; }
          h2 { font-size: 1.5em; }
          h3 { font-size: 1.17em; }
          h4, h5, h6 { font-size: 1em; }
          blockquote { margin-left: 2em; font-style: italic; }
          pre, code { font-family: 'Courier New', monospace; font-size: 10pt;
                      background: #f5f5f5; padding: 0.2em 0.4em; }
          img { max-width: 100%; height: auto; }
          table { border-collapse: collapse; width: 100%; }
          td, th { border: 1px solid #ccc; padding: 0.3em 0.6em; }
          .page-separator { border: none; border-top: 2px solid #bbb;
                            margin: 2em 0; }
          .page-number { color: #888; font-size: 0.85em; text-align: center;
                         display: block; margin-bottom: 1em; }
        </style>
      </head>
      <body>
        <xsl:apply-templates select="doc:body/doc:page"/>
      </body>
    </html>
  </xsl:template>

  <!-- ===== Page ===== -->
  <xsl:template match="doc:page">
    <xsl:if test="position() > 1">
      <hr class="page-separator" role="separator"/>
    </xsl:if>
    <span class="page-number" aria-label="Page {@number}">Page <xsl:value-of select="@number"/></span>
    <xsl:apply-templates select="doc:block"/>
  </xsl:template>

  <!-- ===== Blocks ===== -->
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
  <xsl:template match="doc:block[@type='quote' or @style='Quote']">
    <blockquote><xsl:apply-templates select="doc:run"/></blockquote>
  </xsl:template>
  <xsl:template match="doc:block[@type='code' or @style='Code']">
    <pre><code><xsl:apply-templates select="doc:run"/></code></pre>
  </xsl:template>
  <xsl:template match="doc:block[@type='list']">
    <li><xsl:apply-templates select="doc:run"/></li>
  </xsl:template>
  <xsl:template match="doc:block[@type='image']">
    <figure>
      <img src="{@image}" alt="{@alt}"/>
      <xsl:if test="@alt"><figcaption><xsl:value-of select="@alt"/></figcaption></xsl:if>
    </figure>
  </xsl:template>
  <xsl:template match="doc:block[@type='break']">
    <hr role="separator"/>
  </xsl:template>
  <xsl:template match="doc:block">
    <p><xsl:apply-templates select="doc:run"/></p>
  </xsl:template>

  <!-- ===== Runs ===== -->
  <xsl:template match="doc:run">
    <xsl:variable name="content">
      <xsl:if test="@bold='true'"><b></b></xsl:if>
      <xsl:value-of select="."/>
    </xsl:variable>
    <xsl:call-template name="wrap-run">
      <xsl:with-param name="text" select="."/>
    </xsl:call-template>
  </xsl:template>

  <xsl:template name="wrap-run">
    <xsl:param name="text"/>
    <xsl:variable name="span-needed"
      select="@colour or @highlight or @font-face or @font-size"/>
    <xsl:variable name="inner">
      <xsl:choose>
        <xsl:when test="@strikethrough='true'"><s><xsl:value-of select="$text"/></s></xsl:when>
        <xsl:when test="@superscript='true'"><sup><xsl:value-of select="$text"/></sup></xsl:when>
        <xsl:when test="@subscript='true'"><sub><xsl:value-of select="$text"/></sub></xsl:when>
        <xsl:otherwise><xsl:value-of select="$text"/></xsl:otherwise>
      </xsl:choose>
    </xsl:variable>
    <xsl:variable name="underlined">
      <xsl:choose>
        <xsl:when test="@underline='true'"><u><xsl:copy-of select="$inner"/></u></xsl:when>
        <xsl:otherwise><xsl:copy-of select="$inner"/></xsl:otherwise>
      </xsl:choose>
    </xsl:variable>
    <xsl:variable name="italicised">
      <xsl:choose>
        <xsl:when test="@italic='true'"><em><xsl:copy-of select="$underlined"/></em></xsl:when>
        <xsl:otherwise><xsl:copy-of select="$underlined"/></xsl:otherwise>
      </xsl:choose>
    </xsl:variable>
    <xsl:choose>
      <xsl:when test="@bold='true'"><strong><xsl:copy-of select="$italicised"/></strong></xsl:when>
      <xsl:otherwise><xsl:copy-of select="$italicised"/></xsl:otherwise>
    </xsl:choose>
  </xsl:template>

</xsl:stylesheet>
