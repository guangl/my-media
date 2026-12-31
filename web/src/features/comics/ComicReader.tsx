import { Button, Loader, VisuallyHidden } from "@mantine/core";
import { useLocalStorage, useWindowEvent } from "@mantine/hooks";
import {
  ArrowLeft,
  ArrowRight,
  ChevronLeft,
  ChevronRight,
  Expand,
  ImageOff,
  MoveHorizontal,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { rememberUnit } from "../localMedia/player";
import type { ComicReaderProps } from "../localMedia/player";
import { pageForKey, pageFromInput, swipeKey } from "./navigation";
import "./comicReader.css";

function ComicPage({
  item,
  page,
  url,
  active,
  zoom,
  fitWidth,
}: {
  url: string;
  item: ComicReaderProps["item"];
  page: number;
  active: boolean;
  zoom: number;
  fitWidth: boolean;
}) {
  const [aspect, setAspect] = useState<number | null>(null);
  useLayoutEffect(() => {
    // A preload or a failed image must not move the saved page.
    if (active && aspect) rememberUnit(item, page);
  }, [item, page, active, aspect]);
  if (aspect === 0) {
    return (
      active && (
        <div className="comicStatus" role="alert" dir="ltr">
          <ImageOff size={28} aria-hidden />
          <span>此页无法显示，请检查图片或重新扫描漫画。</span>
          <Button type="button" onClick={() => setAspect(null)}>
            重试本页
          </Button>
        </div>
      )
    );
  }
  return (
    <>
      {active && aspect === null && (
        <div className="comicStatus" role="status" dir="ltr">
          <Loader color="var(--accent)" size="sm" />
          正在读取漫画…
        </div>
      )}
      <img
        src={url}
        alt={`第 ${page + 1} 页`}
        hidden={!active || aspect === null}
        style={{ width: fitWidth ? `${zoom}cqw` : `min(${zoom}cqw, ${(aspect ?? 0) * zoom}cqh)` }}
        fetchPriority={active ? "high" : "low"}
        draggable={false}
        onLoad={({ currentTarget: image }) => setAspect(image.naturalWidth / image.naturalHeight)}
        onError={() => setAspect(0)}
      />
    </>
  );
}

export function ComicReader({ item, total, index, onIndexChange, source }: ComicReaderProps) {
  const [rtl, setRtl] = useLocalStorage({
    key: "mymedia:comic:rtl:" + item.id,
    defaultValue: false,
    getInitialValueInEffect: false,
  });
  const [fitWidth, setFitWidth] = useState(false);
  const [zoom, setZoom] = useState(100);
  const [preview, setPreview] = useState<number>();
  const canvas = useRef<HTMLDivElement>(null);
  const touch = useRef<{ x: number; y: number } | null>(null);
  const step = rtl ? -1 : 1;

  function go(next: number) {
    if (next >= 0 && next < total && next !== index) onIndexChange(next);
  }

  useWindowEvent("keydown", (event) => {
    if (
      event.defaultPrevented ||
      event.ctrlKey ||
      event.metaKey ||
      event.altKey ||
      event.shiftKey ||
      event.isComposing ||
      (event.target instanceof HTMLElement &&
        (event.target.isContentEditable || event.target.matches("input, select, textarea")))
    )
      return;
    const next = pageForKey(event.key, index, total, rtl);
    if (next !== undefined) {
      event.preventDefault();
      go(next);
    }
  });

  useLayoutEffect(() => {
    canvas.current?.scrollTo(0, 0);
    touch.current = null;
  }, [index, rtl, fitWidth]);

  // Keeping the adjacent image mounted avoids downloading a no-store response
  // twice when the reader advances. Never load beyond the next page.
  const pages = index + 1 < total ? [index, index + 1] : [index];
  const direction = rtl ? "从右向左" : "从左向右";

  return (
    <div className="comicReader" role="region" aria-label="漫画阅读器">
      <div
        ref={canvas}
        className="comicCanvas"
        aria-label="漫画页"
        role="group"
        dir={rtl ? "rtl" : "ltr"}
        tabIndex={0}
        style={{ touchAction: zoom > 100 ? "auto" : "pan-y pinch-zoom" }}
        onPointerDown={(event) => {
          touch.current =
            event.isPrimary && event.pointerType === "touch" && zoom <= 100
              ? { x: event.clientX, y: event.clientY }
              : null;
        }}
        onPointerCancel={() => {
          touch.current = null;
        }}
        onPointerUp={(event) => {
          const start = touch.current;
          touch.current = null;
          if (!start) return;
          const key = swipeKey(event.clientX - start.x, event.clientY - start.y);
          if (key) go(index + (key === "ArrowRight" ? step : -step));
        }}
      >
        {pages.map((page) => (
          <ComicPage
            key={source + page}
            url={source + page}
            active={page === index}
            zoom={zoom}
            fitWidth={fitWidth}
            item={item}
            page={page}
          />
        ))}
      </div>
      <div className="comicTools">
        <div className="comicPaging" role="group" aria-label="漫画翻页">
          <button
            type="button"
            aria-label={rtl ? "下一页" : "上一页"}
            title={rtl ? "下一页 (←)" : "上一页 (←)"}
            disabled={rtl ? index === total - 1 : index === 0}
            onClick={() => go(index - step)}
          >
            <ChevronLeft size={22} aria-hidden />
          </button>
          <div className="comicPosition">
            <input
              key={index}
              aria-label="跳至页码"
              title="输入页码后回车"
              type="text"
              inputMode="numeric"
              enterKeyHint="go"
              defaultValue={index + 1}
              onFocus={(event) => event.currentTarget.select()}
              onKeyDown={(event) => {
                if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
                event.preventDefault();
                const page = pageFromInput(event.currentTarget.value, total);
                if (page === undefined) {
                  event.currentTarget.setCustomValidity(`请输入 1 至 ${total} 之间的页码`);
                  event.currentTarget.reportValidity();
                  return;
                }
                go(page);
                event.currentTarget.blur();
              }}
              onInput={(event) => event.currentTarget.setCustomValidity("")}
              onBlur={(event) => {
                event.currentTarget.setCustomValidity("");
                event.currentTarget.value = String(index + 1);
              }}
            />
            <span aria-hidden>/ {total}</span>
            <VisuallyHidden aria-live="polite">
              第 {index + 1} 页，共 {total} 页
            </VisuallyHidden>
          </div>
          <button
            type="button"
            aria-label={rtl ? "上一页" : "下一页"}
            title={rtl ? "上一页 (→)" : "下一页 (→)"}
            disabled={rtl ? index === 0 : index === total - 1}
            onClick={() => go(index + step)}
          >
            <ChevronRight size={22} aria-hidden />
          </button>
          <input
            type="range"
            aria-label="阅读进度"
            aria-valuetext={`第 ${preview ?? index + 1} 页，共 ${total} 页`}
            dir={rtl ? "rtl" : "ltr"}
            min={1}
            max={total}
            disabled={total < 2}
            value={preview ?? index + 1}
            onPointerDown={(event) => {
              event.currentTarget.setPointerCapture(event.pointerId);
              setPreview(index + 1);
            }}
            onPointerUp={(event) => {
              setPreview(undefined);
              go(event.currentTarget.valueAsNumber - 1);
            }}
            onPointerCancel={() => setPreview(undefined)}
            onChange={(event) => {
              const page = event.currentTarget.valueAsNumber;
              if (preview === undefined) go(page - 1);
              else setPreview(page);
            }}
          />
          {preview !== undefined && <output>第 {preview} 页</output>}
        </div>
        <div className="comicDisplay" role="group" aria-label="漫画显示选项">
          <button
            type="button"
            aria-label={"阅读方向，" + direction}
            title="切换阅读方向"
            onClick={() => setRtl(!rtl)}
          >
            {rtl ? <ArrowLeft size={17} aria-hidden /> : <ArrowRight size={17} aria-hidden />}
            {direction}
          </button>
          <button
            type="button"
            aria-label={fitWidth ? "适应整页" : "适应宽度"}
            onClick={() => {
              setFitWidth(!fitWidth);
              setZoom(100);
            }}
          >
            {fitWidth ? <Expand size={17} aria-hidden /> : <MoveHorizontal size={17} aria-hidden />}
            {fitWidth ? "整页" : "适宽"}
          </button>
          <button
            type="button"
            aria-label="缩小"
            title="缩小"
            disabled={zoom <= 50}
            onClick={() => setZoom(zoom - 25)}
          >
            <ZoomOut size={19} aria-hidden />
          </button>
          <button
            type="button"
            className="comicZoomReset"
            aria-label="重置缩放"
            title="重置缩放"
            onClick={() => setZoom(100)}
          >
            {zoom}%
          </button>
          <button
            type="button"
            aria-label="放大"
            title="放大"
            disabled={zoom >= 300}
            onClick={() => setZoom(zoom + 25)}
          >
            <ZoomIn size={19} aria-hidden />
          </button>
        </div>
      </div>
    </div>
  );
}
