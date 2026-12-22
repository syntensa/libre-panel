// The page of a phone, for a browser that does not know script modules: it cannot run the
// program either, and is told so (written so that such a browser reads it).
document.addEventListener("DOMContentLoaded", function () {
  var said = "This browser is too old to draw the panel. Update it, or try another one.";
  function show(text) {
    document.getElementById("start").hidden = false;
    document.getElementById("enter").style.display = "none";
    document.getElementById("hints").style.display = "none";
    document.getElementById("lead").textContent = text;
  }
  show(said);
  var asked = new XMLHttpRequest();
  asked.onload = function () {
    try {
      show(JSON.parse(asked.responseText).words[said] || said);
    } catch (error) {
      // (the English it is)
    }
  };
  asked.open("GET", "phone/words.json");
  asked.send();
});
