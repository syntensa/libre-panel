// A stand-in for data/phone/video.js, for the tests of the phone's page: it asks for the stream,
// waits for its first bytes, then shows one colour; "no" as those bytes: it cannot.
export async function open({ place, url, headers, shown, failed }) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 8;
  const paint = canvas.getContext("2d");
  paint.fillStyle = "rgb(0, 200, 0)";
  paint.fillRect(0, 0, 8, 8);
  const abort = new AbortController();
  const read = async () => {
    const answer = await fetch(url, { headers, signal: abort.signal });
    const { value } = await answer.body.getReader().read();
    if (new TextDecoder().decode(value) === "no") return failed();
    place.append(canvas);
    shown();
  };
  read().catch(() => {});
  return { close: () => abort.abort() };
}
