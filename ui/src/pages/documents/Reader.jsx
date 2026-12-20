import { useEffect, useMemo, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { Document, Page, pdfjs } from "react-pdf";
// the worker that reads PDFs off the main thread, bundled as a file of its own
import pdfWorker from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import constants from "../../common/constants";
import apiService from "../../services/api.service";
import Icon from "../../ui/Icon";
import { Button } from "../../ui/kit";
import ActionBar from "./ActionBar";
import { toast, reason } from "../../ui/toast";

pdfjs.GlobalWorkerOptions.workerSrc = pdfWorker;

function save(blob, filename) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

// One document: its pages as sheets on a desk, with the ink and typed text from the tablet.
export default function Reader({ doc, backTo, actions, version, startPage = 1 }) {
  const [page, setPage] = useState(startPage);
  const [pages, setPages] = useState(0);
  const [failed, setFailed] = useState("");
  const [box, setBox] = useState({ w: 0, h: 0 });
  const [ratio, setRatio] = useState(1404 / 1872);
  const desk = useRef(null);
  // `version` changes when the tablet synced, which reloads the pages
  const file = useMemo(() => `${constants.ROOT_URL}/documents/${doc.id}?v=${version}`, [doc.id, version]);

  useEffect(() => { setPage(startPage); setPages(0); setFailed(""); }, [doc.id, startPage]);
  useEffect(() => {
    const el = desk.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const st = getComputedStyle(el);
      const pad = (a, b) => parseFloat(st[a]) + parseFloat(st[b]);
      setBox({ w: el.clientWidth - pad("paddingLeft", "paddingRight"), h: el.clientHeight - pad("paddingTop", "paddingBottom") });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  // while a document is open the Documents tabs give way to it
  useEffect(() => {
    document.body.classList.add("reading");
    return () => document.body.classList.remove("reading");
  }, []);
  useEffect(() => {
    const key = (e) => {
      if (e.target.closest("input, select, dialog")) return;
      if (e.key === "ArrowLeft") setPage((p) => Math.max(1, p - 1));
      if (e.key === "ArrowRight") setPage((p) => Math.min(pages || 1, p + 1));
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [pages]);

  const download = (type, ext) => apiService.download(doc.id, type)
    .then((blob) => save(blob, `${doc.name}.${ext}`))
    .catch((e) => toast.error(`Could not download "${doc.name}": ${reason(e)}`));

  // the page is as large as fits: by height on wide windows, by width on narrow ones
  const width = box.w > 0 ? Math.max(200, Math.min(box.w, box.h * ratio)) : 0;
  const tools = [
    { label: "Download", icon: "download", items: [
      { label: "PDF with your notes", onClick: () => download(undefined, "pdf") },
      { label: "reMarkable file (.rmdoc)", onClick: () => download("rmdoc", "rmdoc") },
    ] },
    ...(actions || []),
  ];

  return (
    <div className="reader">
      {/* one line: the way back, the name, the pages, and what can be done with it, as on the Documents bar */}
      <div className="reader-head">
        <Link className="k-back" to={backTo} aria-label="Back to the folder"><Icon name="left" /><span className="hide-small">Back</span></Link>
        <h1>{doc.name}</h1>
        {pages > 1 && (
          <span className="reader-pages">
            <Button small variant="quiet" icon="left" label="Previous page" disabled={page <= 1} onClick={() => setPage(page - 1)} />
            <span className="pages">{page} of {pages}</span>
            <Button small variant="quiet" icon="right" label="Next page" disabled={page >= pages} onClick={() => setPage(page + 1)} />
          </span>
        )}
        <ActionBar actions={tools} label="Document" bare />
      </div>
      <div className="desk" ref={desk}>
        {failed ? (
          <div className="empty">
            <strong>This document can not be shown here</strong>
            {failed} You can still download it.
          </div>
        ) : (
          <Document file={file} loading={<span className="spinner" aria-label="Loading" />} error=""
            onLoadSuccess={(pdf) => { setPages(pdf.numPages); setPage((p) => Math.min(p, pdf.numPages)); }}
            onLoadError={(e) => setFailed(/epub/i.test(doc.type || "") ? "EPUB files have no preview." : `${reason(e)}.`)}>
            {width > 0 && pages > 0 && (
              <Page pageNumber={Math.min(page, pages)} width={width} renderAnnotationLayer={false} renderTextLayer={false}
                onLoadSuccess={(p) => { const v = p.getViewport({ scale: 1 }); setRatio(v.width / v.height); }} />
            )}
          </Document>
        )}
      </div>
    </div>
  );
}
