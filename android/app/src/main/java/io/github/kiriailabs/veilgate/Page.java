package io.github.kiriailabs.veilgate;

/** The scripts the app runs inside the dashboard. */
final class Page {
    private Page() {}

    /**
     * Tells the app the page's colour, and hands it the files the page makes: a
     * WebView cannot download those itself, as they have no address outside the page.
     */
    static final String SETUP = """
        (() => {
          if (window.veilgateReady) return;
          window.veilgateReady = true;
          const colour = () => VeilgateApp.colour(getComputedStyle(document.body).backgroundColor);
          new MutationObserver(colour).observe(document.documentElement, { attributeFilter: ["data-theme"] });
          matchMedia("(prefers-color-scheme: dark)").addEventListener("change", colour);
          colour();
          const files = new Map();
          const make = URL.createObjectURL, drop = URL.revokeObjectURL;
          URL.createObjectURL = (file) => {
            const url = make.call(URL, file);
            if (file instanceof Blob) files.set(url, file);
            return url;
          };
          URL.revokeObjectURL = (url) => { files.delete(url); drop.call(URL, url); };
          const click = HTMLAnchorElement.prototype.click;
          HTMLAnchorElement.prototype.click = function () {
            const file = this.hasAttribute("download") && files.get(this.href);
            if (!file) return click.call(this);
            const reader = new FileReader();
            reader.onload = () => VeilgateApp.save(this.download, file.type, reader.result.split(",")[1] || "");
            reader.readAsDataURL(file);
          };
        })()""";

    /** Closes whatever lies over the page. Answers whether there was anything. */
    static final String BACK = """
        (() => {
          const dialogs = document.querySelectorAll("dialog[open]");
          if (dialogs.length) {
            dialogs[dialogs.length - 1].dispatchEvent(new Event("cancel", { cancelable: true }));
            return true;
          }
          const menu = document.querySelector(".popover-scrim");
          if (menu) {
            menu.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
            return true;
          }
          const drawer = document.querySelector(".drawer-open .drawer-scrim");
          if (drawer) {
            drawer.click();
            return true;
          }
          if (document.querySelector(".thread.picking")) {
            window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
            return true;
          }
          return false;
        })()""";
}
