"""German texts of the user interface.

The key is the English text as it stands in the code, the value the German
translation. Placeholders in braces must be the same in both. A test checks
that every text that the code passes to ``tr`` or ``N_`` has an entry here.

@relation(ARCH-020, scope=file)
"""

TEXTS = {
    "obstacle": "Hindernis",
    "normal": "normal",
    "prefer": "bevorzugen",
    "avoid": "meiden",
    "exclude": "ausschließen",
    "none": "keine",
    "horizontal": "waagrecht",
    "vertical": "senkrecht",
    "only 90°": "nur 90°",
    "any": "beliebig",
    "no intervention": "kein Eingriff",
    "shove": "schieben",
    "rip up": "auflösen",
    (
        "A via counts like {cost} mm of track. The core changes the layer and back again if the path "
        "without vias would be longer by more than {detour} mm. Sensible values are {low} to {high} mm, "
        "the default is {default} mm: small values for dense boards with many layer changes, large ones "
        "for few vias and longer detours."
    ): (
        "Ein Via zählt wie {cost} mm Leiterbahn. Der Kern wechselt die Lage und wieder zurück, wenn der "
        "Weg ohne Vias um mehr als {detour} mm länger wäre. Sinnvoll sind {low} bis {high} mm, die "
        "Vorgabe ist {default} mm: kleine Werte für dichte Platinen mit vielen Lagenwechseln, große für "
        "wenige Vias und längere Umwege."
    ),
    "Tracks run horizontally, vertically or at 45°.": "Leiterbahnen laufen waagrecht, senkrecht oder unter 45°.",
    "Tracks run only horizontally and vertically.": "Leiterbahnen laufen nur waagrecht und senkrecht.",
    (
        "The core searches in 45° steps and then straightens the path where nothing is in the way. On "
        "layers with a preferred direction it stays at 45°."
    ): (
        "Der Kern sucht in 45°-Schritten und zieht den Weg danach gerade, wo nichts im Weg ist. Auf Lagen "
        "mit Vorzugsrichtung bleibt es bei 45°."
    ),
    "Existing tracks and vias stay as they are. What cannot get past them stays open.": (
        "Vorhandene Leiterbahnen und Vias bleiben, wie sie sind. Was nur an ihnen vorbei nicht geht, "
        "bleibt offen."
    ),
    (
        "If a connection finds no path, tracks and vias of other nets may give way. The core lays them "
        "anew, they stay connected and keep the rules. Locked items only give way after a confirmation."
    ): (
        "Findet eine Verbindung keinen Weg, dürfen Leiterbahnen und Vias anderer Netze ausweichen. Der "
        "Kern verlegt sie neu, sie bleiben verbunden und halten die Regeln ein. Gesperrtes weicht erst "
        "nach Rückfrage."
    ),
    (
        "Like \"shove\". If something stays open, DiggerRouter may also remove tracks and vias of other "
        "nets and reroutes these nets itself afterwards. The result only counts if fewer connections stay "
        "open with it. Routing then takes considerably longer."
    ): (
        "Wie \"schieben\". Bleibt dabei etwas offen, darf DiggerRouter Leiterbahnen und Vias anderer Netze "
        "auch entfernen und routet diese Netze danach selbst neu. Das Ergebnis gilt nur, wenn damit "
        "weniger Verbindungen offen bleiben. Das Routen dauert dann deutlich länger."
    ),
    "factor {value}": "Faktor {value}",
    (
        "No track and no via runs through the copper zone of a foreign net. What can only be reached "
        "through a zone stays open."
    ): (
        "Keine Leiterbahn und kein Via führt durch die Kupferfläche eines fremden Netzes. Was nur durch "
        "eine Fläche erreichbar ist, bleibt offen."
    ),
    "A track through the copper zone of a foreign net costs as much as anywhere else.": "Eine Leiterbahn durch die Kupferfläche eines fremden Netzes kostet so viel wie überall.",
    (
        "1 mm of track in the copper zone of a foreign net counts like {value} mm. The core accepts "
        "detours and other layers for it, the zone is more likely to stay whole."
    ): (
        "1 mm Leiterbahn in der Kupferfläche eines fremden Netzes zählt wie {value} mm. Der Kern nimmt "
        "dafür Umwege und andere Lagen in Kauf, die Fläche bleibt eher ganz."
    ),
    "The net {name} contains one locked track or via. Delete it too?": "Das Netz {name} enthält eine gesperrte Leiterbahn oder ein gesperrtes Via. Auch diese löschen?",
    "The net {name} contains {count} locked tracks or vias. Delete these too?": "Das Netz {name} enthält {count} gesperrte Leiterbahnen oder Vias. Auch diese löschen?",
    " and {count} more": " und {count} weitere",
    "The nets {names} contain one locked track or via. Delete it too?": "Die Netze {names} enthalten eine gesperrte Leiterbahn oder ein gesperrtes Via. Auch diese löschen?",
    "The nets {names} contain {count} locked tracks or vias. Delete these too?": "Die Netze {names} enthalten {count} gesperrte Leiterbahnen oder Vias. Auch diese löschen?",
    "only one endpoint": "nur ein Endpunkt",
    "not routed": "nicht geroutet",
    "partly routed": "teilweise geroutet",
    "completely routed": "vollständig geroutet",
    "… and {rest} more": "… und {rest} weitere",
    "{total} nets: {routed} complete, {partial} partial, {unrouted} not routed": "{total} Netze: {routed} vollständig, {partial} teilweise, {unrouted} nicht geroutet",
    ", {single} with only one endpoint": ", {single} mit nur einem Endpunkt",
    "no copper layer": "keiner Kupferlage",
    "{net} on {where}": "{net} auf {where}",
    "No board is open in KiCad.": "In KiCad ist keine Platine offen.",
    "A different board is open in KiCad in the meantime. Nothing was routed.": "In KiCad ist inzwischen eine andere Platine offen. Es wurde nichts geroutet.",
    "{variable} does not point to a file: {path}": "{variable} zeigt auf keine Datei: {path}",
    "No routing core found for the platform {platform}. Available in the package: {available}.": "Kein Routing-Kern für die Plattform {platform} gefunden. Im Paket vorhanden: {available}.",
    "return code {code}": "Rückgabewert {code}",
    "The routing core did not answer: {detail}": "Der Routing-Kern hat nicht geantwortet: {detail}",
    "Unknown error": "Unbekannter Fehler",
    "The routing core does not state its version: {error}": "Der Routing-Kern nennt seine Version nicht: {error}",
    "The routing core {path} is older than the plugin and cannot route. Please reinstall the plugin.": (
        "Der Routing-Kern {path} ist älter als das Plugin und kann nicht routen. Bitte das Plugin neu "
        "installieren."
    ),
    "closing parenthesis without an opening one": "schließende Klammer ohne öffnende",
    "string without an end": "Zeichenkette ohne Ende",
    "opening parenthesis without a closing one": "öffnende Klammer ohne schließende",
    "The project file {path} cannot be read: {error}": "Die Projektdatei {path} lässt sich nicht lesen: {error}",
    "The custom rules in {path} cannot be read: {error}": "Die eigenen Regeln in {path} lassen sich nicht lesen: {error}",
    "missing ({problem})": "fehlt ({problem})",
    "DiggerRouter cannot open a window: wxPython is missing.": "DiggerRouter kann kein Fenster öffnen: wxPython fehlt.",
    "Python in use: {python} (version {version}).": "Verwendetes Python: {python} (Version {version}).",
    "Error: {problem}": "Fehler: {problem}",
    "How to fix it:": "So lässt es sich beheben:",
    (
        "1. Install the wxPython of the distribution, on Debian, Ubuntu and Mint: sudo apt install "
        "python3-wxgtk4.0"
    ): (
        "1. wxPython der Distribution installieren, unter Debian, Ubuntu und Mint: sudo apt install "
        "python3-wxgtk4.0"
    ),
    (
        "2. In KiCad under Preferences > Plugins, enter the Python of the distribution as the Python "
        "interpreter, usually /usr/bin/python3."
    ): (
        "2. In KiCad unter Einstellungen > Plugins als Python-Interpreter das Python der Distribution "
        "eintragen, meist /usr/bin/python3."
    ),
    (
        "3. There, right-click an action of DiggerRouter, choose \"Recreate Plugin Environment\" and "
        "restart KiCad."
    ): (
        "3. Dort mit Rechtsklick auf eine Aktion von DiggerRouter \"Recreate Plugin Environment\" wählen "
        "und KiCad neu starten."
    ),
    (
        "In KiCad under Preferences > Plugins, right-click an action of DiggerRouter, choose \"Recreate "
        "Plugin Environment\" and restart KiCad."
    ): (
        "In KiCad unter Einstellungen > Plugins mit Rechtsklick auf eine Aktion von DiggerRouter "
        "\"Recreate Plugin Environment\" wählen und KiCad neu starten."
    ),
    "DiggerRouter: Move locked items?": "DiggerRouter: Gesperrte Elemente verschieben?",
    "Move": "Verschieben",
    "Leave in place": "Liegen lassen",
    "DiggerRouter: Routing cancelled": "DiggerRouter: Routen abgebrochen",
    "Keep": "Beibehalten",
    "Everything stays that was laid until the cancellation.": "Alles bleibt, was bis zum Abbruch verlegt ist.",
    "Removes what this run has laid for the net {net}. Finished nets stay.": "Entfernt, was dieser Lauf für das Netz {net} verlegt hat. Fertige Netze bleiben.",
    "Delete unfinished net": "Unfertiges Netz löschen",
    "State before routing": "Zustand vor dem Routen",
    "Removes everything that this run has laid.": "Entfernt alles, was dieser Lauf verlegt hat.",
    "Routing {name} …": "Route {name} …",
    "Routing {count} nets …": "Route {count} Netze …",
    "No net is selected. Route the one unfinished net instead?": "Es ist kein Netz ausgewählt. Stattdessen das eine unfertige Netz routen?",
    "No net is selected. Route all {count} unfinished nets instead?": "Es ist kein Netz ausgewählt. Stattdessen alle {count} unfertigen Netze routen?",
    "Cancelling routing …": "Breche das Routen ab …",
    "The selection contains no net. Please select a pad, a track, a via or a component.": "Die Auswahl enthält kein Netz. Bitte ein Pad, eine Leiterbahn, ein Via oder ein Bauteil auswählen.",
    "No net is selected, and all nets of the board are completely routed.": "Es ist kein Netz ausgewählt, und alle Netze der Platine sind fertig geroutet.",
    "Route": "Routen",
    "Cancel": "Abbrechen",
    "Routing is not possible: {error}": "Routen nicht möglich: {error}",
    "Routing failed: {error}": "Routen fehlgeschlagen: {error}",
    "Open connections:\n{details}": "Offene Verbindungen:\n{details}",
    "The selected nets are already completely routed.": "Die ausgewählten Netze sind schon fertig geroutet.",
    "not reachable ({error})": "nicht erreichbar ({error})",
    "not readable ({error})": "nicht lesbar ({error})",
    (
        "{total} nets, of which {routed} complete, {partial} partial and {unrouted} not routed, {single} "
        "with only one endpoint"
    ): (
        "{total} Netze, davon {routed} vollständig, {partial} teilweise und {unrouted} nicht geroutet, "
        "{single} mit nur einem Endpunkt"
    ),
    "Platform: {platform}": "Plattform: {platform}",
    "Routing core: {error}": "Routing-Kern: {error}",
    "Routing core: start failed ({error})": "Routing-Kern: Start fehlgeschlagen ({error})",
    "Routing core: {version} ({os}/{arch})": "Routing-Kern: {version} ({os}/{arch})",
    "Warning: plugin and routing core have different versions.": "Warnung: Plugin und Routing-Kern haben verschiedene Versionen.",
    "Board: {summary}": "Platine: {summary}",
    "DiggerRouter: rip up {net}": "DiggerRouter: {net} auflösen",
    "DiggerRouter: rip up {count} nets": "DiggerRouter: {count} Netze auflösen",
    "DiggerRouter: route {net}": "DiggerRouter: {net} routen",
    "DiggerRouter: route {count} nets": "DiggerRouter: {count} Netze routen",
    "Routing is cancelled. Until then DiggerRouter has laid {laid} in one net.": "Das Routen ist abgebrochen. Bis dahin hat DiggerRouter {laid} in einem Netz verlegt.",
    "Routing is cancelled. Until then DiggerRouter has laid {laid} in {count} nets.": "Das Routen ist abgebrochen. Bis dahin hat DiggerRouter {laid} in {count} Netzen verlegt.",
    " The net {net} was still in progress (1 item).": " Das Netz {net} war noch in Arbeit (1 Element).",
    " The net {net} was still in progress ({count} items).": " Das Netz {net} war noch in Arbeit ({count} Elemente).",
    "\n\nWhat should happen to the unfinished routing?": "\n\nWas soll mit dem unfertigen Routing geschehen?",
    "Improving {net}": "Verbessere {net}",
    "Routing {net}": "Route {net}",
    " ({complete} of {total} nets finished)": " ({complete} von {total} Netzen fertig)",
    ", pass {number}": ", Durchgang {number}",
    ", repetition {number}": ", Wiederholung {number}",
    "One locked track or via is in the way of an open connection.": "Eine gesperrte Leiterbahn oder ein gesperrtes Via ist einer offenen Verbindung im Weg.",
    "{count} locked tracks or vias are in the way of an open connection.": "{count} gesperrte Leiterbahnen oder Vias sind einer offenen Verbindung im Weg.",
    (
        "\n\nMay DiggerRouter also move locked items? Routing then runs once more. DiggerRouter lays moved "
        "items anew, they are no longer locked afterwards."
    ): (
        "\n\nDarf DiggerRouter auch gesperrte Elemente verschieben? Das Routen läuft dann noch einmal. "
        "Verschobene Elemente verlegt DiggerRouter neu, sie sind danach nicht mehr gesperrt."
    ),
    "The board has changed during routing. Nothing was laid. Please route again.": "Die Platine hat sich während des Routens geändert. Es wurde nichts verlegt. Bitte noch einmal routen.",
    "1 track": "1 Leiterbahn",
    "{count} tracks": "{count} Leiterbahnen",
    "1 via": "1 Via",
    "{count} vias": "{count} Vias",
    "{tracks} and {vias}": "{tracks} und {vias}",
    " (search stopped at its limit)": " (Suche an ihrer Grenze abgebrochen)",
    "… and {count} more nets": "… und {count} weitere Netze",
    "There was nothing to route.": "Es gab nichts zu routen.",
    "{names} belongs to a net class that is excluded from routing in the settings.": "{names} gehört zu einer Netzklasse, die in den Einstellungen vom Routen ausgeschlossen ist.",
    "{count} nets ({names}) belong to a net class that is excluded from routing in the settings.": (
        "{count} Netze ({names}) gehören zu einer Netzklasse, die in den Einstellungen vom Routen "
        "ausgeschlossen ist."
    ),
    " Undo with Ctrl+Z in the PCB editor.": " Rückgängig mit Strg+Z im PCB-Editor.",
    "Routing cancelled. ": "Routen abgebrochen. ",
    "Time limit reached. ": "Zeitlimit erreicht. ",
    "Nothing was laid, the board is as before routing.": "Es wurde nichts verlegt, die Platine ist wie vor dem Routen.",
    " 1 item discarded.": " 1 Element verworfen.",
    " {count} items discarded.": " {count} Elemente verworfen.",
    " Ripped up and not completely reconnected: {names}.": " Aufgelöst und nicht wieder vollständig verbunden: {names}.",
    " For this, 1 existing item of {names} was removed and the nets were rerouted.": " Dafür 1 vorhandenes Element von {names} entfernt und die Netze neu geroutet.",
    " For this, {count} existing items of {names} were removed and the nets were rerouted.": " Dafür {count} vorhandene Elemente von {names} entfernt und die Netze neu geroutet.",
    " For this, 1 existing item of {names} was laid anew.": " Dafür 1 vorhandenes Element von {names} neu verlegt.",
    " For this, {count} existing items of {names} were laid anew.": " Dafür {count} vorhandene Elemente von {names} neu verlegt.",
    " 1 locked item is in the way and stayed in place.": " 1 gesperrtes Element ist im Weg und blieb liegen.",
    " {count} locked items are in the way and stayed in place.": " {count} gesperrte Elemente sind im Weg und blieben liegen.",
    "{net} routed: {laid} laid.": "{net} geroutet: {laid} verlegt.",
    "{count} nets routed: {laid} laid.": "{count} Netze geroutet: {laid} verlegt.",
    "{net} stayed incomplete: {laid} laid.": "{net} ist unvollständig geblieben: {laid} verlegt.",
    "{done} of {count} nets completely routed: {laid} laid.": "{done} von {count} Netzen vollständig geroutet: {laid} verlegt.",
    (
        "New tracks run through the copper zone of {names}. Please refill the zones (key B) and then "
        "check the state of these nets."
    ): (
        "Neue Leiterbahnen laufen durch die Kupferfläche von {names}. Bitte die Flächen neu füllen (Taste "
        "B) und danach den Stand dieser Netze prüfen."
    ),
    (
        "New tracks run through copper zones of {names}. Please refill the zones (key B) and then check "
        "the state of these nets."
    ): (
        "Neue Leiterbahnen laufen durch Kupferflächen von {names}. Bitte die Flächen neu füllen (Taste B) "
        "und danach den Stand dieser Netze prüfen."
    ),
    (
        "DiggerRouter could not evaluate the custom rule {names} on track width: rules that distinguish "
        "by layer and net class are understood. The new tracks have the width of their net class. Please "
        "check with the DRC of KiCad."
    ): (
        "Die eigene Regel {names} zur Leiterbahnbreite konnte DiggerRouter nicht auswerten: Verstanden "
        "werden Regeln, die nach Lage und Netzklasse unterscheiden. Die neuen Leiterbahnen haben die "
        "Breite ihrer Netzklasse. Bitte mit dem DRC von KiCad prüfen."
    ),
    (
        "DiggerRouter could not evaluate the custom rules {names} on track width: rules that distinguish "
        "by layer and net class are understood. The new tracks have the width of their net class. Please "
        "check with the DRC of KiCad."
    ): (
        "Die eigenen Regeln {names} zur Leiterbahnbreite konnten DiggerRouter nicht auswerten: Verstanden "
        "werden Regeln, die nach Lage und Netzklasse unterscheiden. Die neuen Leiterbahnen haben die "
        "Breite ihrer Netzklasse. Bitte mit dem DRC von KiCad prüfen."
    ),
    (
        "DiggerRouter could not evaluate the custom rule {names} on track length: conditions with net "
        "class and net name are understood. The run has moved tracks of other nets. Please check with the "
        "DRC of KiCad."
    ): (
        "Die eigene Regel {names} zur Leitungslänge konnte DiggerRouter nicht auswerten: Verstanden "
        "werden Bedingungen mit Netzklasse und Netzname. Der Lauf hat Leiterbahnen anderer Netze "
        "verschoben. Bitte mit dem DRC von KiCad prüfen."
    ),
    (
        "DiggerRouter could not evaluate the custom rules {names} on track length: conditions with net "
        "class and net name are understood. The run has moved tracks of other nets. Please check with the "
        "DRC of KiCad."
    ): (
        "Die eigenen Regeln {names} zur Leitungslänge konnten DiggerRouter nicht auswerten: Verstanden "
        "werden Bedingungen mit Netzklasse und Netzname. Der Lauf hat Leiterbahnen anderer Netze "
        "verschoben. Bitte mit dem DRC von KiCad prüfen."
    ),
    "{net} on {layer}: {pads}": "{net} auf {layer}: {pads}",
    (
        "Attention: after filling, a copper zone falls apart. These pads then no longer hang on the main "
        "part of their zone, please check:\n"
    ): (
        "Achtung: Nach dem Füllen zerfällt eine Kupferfläche. Diese Pads hängen dann nicht mehr am "
        "Hauptteil ihrer Fläche, bitte prüfen:\n"
    ),
    (
        "Already before routing, the board contained 1 place where copper does not keep the clearance to "
        "another net or to the board edge. Routing has not changed that and has not added another one:\n"
    ): (
        "Die Platine enthielt schon vor dem Routen 1 Stelle, an der Kupfer den Abstand zu einem anderen "
        "Netz oder zum Platinenrand nicht einhält. Das Routen hat daran nichts geändert und keine weitere "
        "hinzugefügt:\n"
    ),
    (
        "Already before routing, the board contained {count} places where copper does not keep the "
        "clearance to another net or to the board edge. Routing has not changed that and has not added "
        "another one:\n"
    ): (
        "Die Platine enthielt schon vor dem Routen {count} Stellen, an denen Kupfer den Abstand zu einem "
        "anderen Netz oder zum Platinenrand nicht einhält. Das Routen hat daran nichts geändert und keine "
        "weitere hinzugefügt:\n"
    ),
    "Track": "Leiterbahn",
    "Graphic": "Grafik",
    "Copper": "Kupfer",
    "board edge": "Platinenrand",
    "{gap} mm are required": "verlangt sind {gap} mm",
    "the copper touches": "das Kupfer berührt sich",
    "{a} and {b} on {layer}, {need}": "{a} und {b} auf {layer}, {need}",
    "DiggerRouter: Settings": "DiggerRouter: Einstellungen",
    "Layers": "Lagen",
    "Layer": "Lage",
    "Usage": "Nutzung",
    "Preferred direction": "Vorzugsrichtung",
    (
        "prefer: tracks primarily here. avoid: only if there is no connection without this layer. "
        "exclude: no track on this layer."
    ): (
        "bevorzugen: Leiterbahnen vorrangig hier. meiden: nur, wenn es ohne diese Lage keine Verbindung "
        "gibt. ausschließen: keine Leiterbahn auf dieser Lage."
    ),
    "Tracks on this layer run primarily in this direction.": "Leiterbahnen laufen auf dieser Lage vorrangig in dieser Richtung.",
    "Place vias": "Vias setzen",
    "Without the check mark the core only connects what works without a layer change.": "Ohne Häkchen verbindet der Kern nur, was ohne Lagenwechsel geht.",
    "Allow a via in an SMD pad of the same net": "Via im SMD-Pad des eigenen Netzes erlauben",
    (
        "A via in a pad draws solder away during soldering if it is not filled. In large thermal pads a "
        "via is always allowed."
    ): (
        "Ein Via im Pad zieht beim Löten Lot ab, wenn es nicht gefüllt ist. In großflächigen thermischen "
        "Pads ist ein Via immer erlaubt."
    ),
    "Cost of a via:": "Kosten eines Vias:",
    "mm of track": "mm Leiterbahn",
    "The core only takes them if the board allows them in its setup. ": "Der Kern nimmt sie nur, wenn die Platine sie in ihren Einstellungen erlaubt. ",
    "Via across a part of the layers:": "Via über einen Teil der Lagen:",
    "Per layer change the cheapest type wins, at equal cost the through via.": "Je Lagenwechsel gewinnt der billigste Typ, bei gleichen Kosten das durchgehende Via.",
    "Microvia:": "Microvia:",
    "A microvia connects two neighbouring layers and has the dimensions from the net class.": "Ein Microvia verbindet zwei benachbarte Lagen und hat die Maße aus der Netzklasse.",
    "Net classes": "Netzklassen",
    "Net class": "Netzklasse",
    "route first": "zuerst routen",
    "do not route": "nicht routen",
    "do not shove": "nicht verschieben",
    "pull tight": "straffen",
    "also across zones": "auch über Flächen",
    "Angles": "Winkel",
    "Nets of this class get the best path: the core routes them before all others.": "Netze dieser Klasse bekommen den besten Weg: Der Kern routet sie vor allen anderen.",
    "The core does not touch nets of this class.": "Netze dieser Klasse fasst der Kern nicht an.",
    "Tracks and vias of this class stay in place, even if another net needs room at the level \"shove\".": (
        "Leiterbahnen und Vias dieser Klasse bleiben liegen, auch wenn ein anderes Netz in der Stufe "
        "\"schieben\" Platz braucht."
    ),
    (
        "The core removes unnecessary bends from the tracks of this class. Without the check mark they "
        "stay as the search found them."
    ): (
        "Der Kern entfernt unnötige Knicke aus den Leiterbahnen dieser Klasse. Ohne Haken bleiben sie, "
        "wie die Suche sie gefunden hat."
    ),
    (
        "The core connects the nets of this class with tracks also where a copper zone already connects "
        "them. Without the check mark the zone is sufficient."
    ): (
        "Der Kern verbindet die Netze dieser Klasse auch dort mit Leiterbahnen, wo eine Kupferfläche sie "
        "schon verbindet. Ohne Haken genügt die Fläche."
    ),
    "like default": "wie Vorgabe",
    "Angles of the tracks for the nets of this class.": "Winkel der Leiterbahnen für die Netze dieser Klasse.",
    "Ripping up copper of a net with priority costs:": "Kupfer eines Netzes mit Vorrang auflösen kostet:",
    (
        "Applies at the level \"rip up\", per track or via: a net with priority only gives way when the "
        "detour would be longer. Other nets cost 2 mm."
    ): (
        "Gilt in der Stufe \"auflösen\", je Leiterbahn oder Via: Erst wenn der Umweg länger würde, weicht "
        "ein Netz mit Vorrang. Andere Netze kosten 2 mm."
    ),
    "Angles of the tracks": "Winkel der Leiterbahnen",
    "Default:": "Vorgabe:",
    "Tracks through foreign copper zones": "Leiterbahnen durch fremde Kupferflächen",
    "Copper zone": "Kupferfläche",
    "For foreign nets": "Für fremde Netze",
    "Cost factor": "Kostenfaktor",
    "Default for all zones": "Vorgabe für alle Flächen",
    "All zones of {net}": "Alle Flächen von {net}",
    "like all of {net}": "wie alle von {net}",
    "cost factor": "Kostenfaktor",
    (
        "cost factor: the length of a foreign track in the zone counts that many times. obstacle: no "
        "foreign track and no foreign via in the zone."
    ): (
        "Kostenfaktor: Die Länge einer fremden Leiterbahn in der Fläche zählt so viele Male. Hindernis: "
        "Keine fremde Leiterbahn und kein fremdes Via in der Fläche."
    ),
    "Intervention level": "Eingriffstiefe",
    "What DiggerRouter may do with existing tracks and vias of other nets.": "Was DiggerRouter mit vorhandenen Leiterbahnen und Vias anderer Netze tun darf.",
    (
        "Copper that gives way may itself displace further copper. The number says how long this chain "
        "becomes at most. Larger values find more connections and take longer."
    ): (
        "Kupfer, das ausweicht, darf selbst weiteres verdrängen. Die Zahl nennt, wie lang diese Kette "
        "höchstens wird. Größere Werte finden mehr Verbindungen und dauern länger."
    ),
    "Existing copper:": "Vorhandenes Kupfer:",
    "Shove depth:": "Tiefe beim Schieben:",
    "End of routing": "Ende des Routens",
    "What stays open in one pass is tried more thoroughly by the next.": "Was in einem Durchgang offen bleibt, versucht der nächste gründlicher.",
    "After this many passes in a row without a new connection, routing ends.": "Nach so vielen Durchgängen in Folge ohne neue Verbindung endet das Routen.",
    "After that, routing ends with the state it has reached.": "Danach endet das Routen mit dem Stand, den es erreicht hat.",
    (
        "After routing, the core lays every connection once more where it joins its net more briefly or "
        "with fewer vias. One pass takes one to two times as long as the routing itself, 0 switches it "
        "off."
    ): (
        "Nach dem Routen legt der Kern jede Verbindung noch einmal, wo sie kürzer oder mit weniger Vias "
        "an ihr Netz anschließt. Ein Durchgang dauert ein- bis zweimal so lange wie das Routen selbst, 0 "
        "schaltet das ab."
    ),
    (
        "If connections stay open, the core routes once more from scratch: first with the open nets at "
        "the start of the order, then additionally without preferred directions and with half the via "
        "cost. The best result counts. Every repetition takes about as long as the routing itself, 0 "
        "switches it off."
    ): (
        "Bleiben Verbindungen offen, routet der Kern noch einmal von vorn: zuerst mit den offenen Netzen "
        "am Anfang der Reihenfolge, dann zusätzlich ohne Vorzugsrichtungen und mit halben Via-Kosten. Es "
        "gilt das beste Ergebnis. Jede Wiederholung dauert etwa so lange wie das Routen selbst, 0 "
        "schaltet das ab."
    ),
    "Largest number of passes:": "Größte Zahl von Durchgängen:",
    "Passes without progress:": "Durchgänge ohne Fortschritt:",
    "Repetitions with fallback strategy:": "Wiederholungen mit Ausweichstrategie:",
    "Passes of post-optimisation:": "Durchgänge der Nachoptimierung:",
    "Time limit in minutes:": "Zeitlimit in Minuten:",
    "Defaults": "Vorgaben",
    "Resets all inputs to the defaults. Saving only happens with OK.": "Setzt alle Eingaben auf die Vorgaben zurück. Gespeichert wird erst mit OK.",
    "Own choice per net: {nets}{more}. It can be changed in the context menu of the signal list.": "Eigene Wahl je Netz: {nets}{more}. Sie lässt sich im Kontextmenü der Signalliste ändern.",
    "Net": "Netz",
    "Connected": "Verbunden",
    "Routed [mm]": "Geroutet [mm]",
    "Routing failed": "Routen fehlgeschlagen",
    "Routing failed: {message}": "Routen fehlgeschlagen: {message}",
    "Ripping up failed": "Auflösen fehlgeschlagen",
    "Ripping up failed: {message}": "Auflösen fehlgeschlagen: {message}",
    "Angles of the tracks for {nets}": "Winkel der Leiterbahnen für {nets}",
    "like net class": "wie Netzklasse",
    "different": "verschieden",
    "{nets}: tracks like the net class from the next routing on.": "{nets}: Leiterbahnen ab dem nächsten Routen wie die Netzklasse.",
    "{nets}: tracks with angles \"{angles}\" from the next routing on.": "{nets}: Leiterbahnen ab dem nächsten Routen mit Winkeln \"{angles}\".",
    "Routing {nets} …": "Route {nets} …",
    "Ripping up {nets} …": "Löse {nets} auf …",
    "The chosen nets contain one locked item. Delete it too?": "Die gewählten Netze enthalten ein gesperrtes Element. Auch diese löschen?",
    "The chosen nets contain {count} locked items. Delete these too?": "Die gewählten Netze enthalten {count} gesperrte Elemente. Auch diese löschen?",
    "There was nothing to rip up.": "Es gab nichts aufzulösen.",
    "{nets} ripped up: 1 item deleted. Undo with Ctrl+Z in the PCB editor.": "{nets} aufgelöst: 1 Element gelöscht. Rückgängig mit Strg+Z im PCB-Editor.",
    "{nets} ripped up: {count} items deleted. Undo with Ctrl+Z in the PCB editor.": "{nets} aufgelöst: {count} Elemente gelöscht. Rückgängig mit Strg+Z im PCB-Editor.",
    "{count} nets": "{count} Netze",
    "KiCad is not reachable.": "KiCad ist nicht erreichbar.",
    "KiCad is busy.": "KiCad ist beschäftigt.",
    "A different board is open in KiCad in the meantime. Please open the settings again.": "In KiCad ist inzwischen eine andere Platine offen. Bitte die Einstellungen noch einmal öffnen.",
    "DiggerRouter: Signal list": "DiggerRouter: Signalliste",
    "Search nets": "Netze suchen",
    "Keep on top": "Im Vordergrund halten",
    "The window stays visible above the PCB editor.": "Das Fenster bleibt über dem PCB-Editor sichtbar.",
    "Settings …": "Einstellungen …",
    "Layers, vias, net classes and limits for routing this board.": "Lagen, Vias, Netzklassen und Grenzen für das Routen dieser Platine.",
    "select all": "alle auswählen",
    "select none": "keine auswählen",
    "route": "routen",
    "Adds the missing connections of the marked nets. Existing tracks stay.": "Ergänzt die fehlenden Verbindungen der markierten Netze. Vorhandene Leiterbahnen bleiben.",
    "Deletes all tracks and vias of the marked nets.": "Löscht alle Leiterbahnen und Vias der markierten Netze.",
    "Cancel routing": "Routen abbrechen",
    "Cancels the running routing. After that the plugin asks what should stay.": "Bricht das laufende Routen ab. Danach fragt das Plugin, was bleiben soll.",
    "Reading the board …": "Lese die Platine …",
    "Marked nets:": "Markierte Netze:",
    " The list shows the last known state.": " Die Liste zeigt den letzten bekannten Stand.",
    "Settings": "Einstellungen",
    (
        "The board does not belong to a saved project. Please save the project in KiCad, then settings "
        "can be stored for it."
    ): (
        "Die Platine gehört zu keinem gespeicherten Projekt. Bitte das Projekt in KiCad speichern, dann "
        "lassen sich Einstellungen dazu ablegen."
    ),
    "The board has changed in the meantime. The settings are not saved.": "Die Platine hat inzwischen gewechselt. Die Einstellungen sind nicht gespeichert.",
    "Settings not saved": "Einstellungen nicht gespeichert",
    "Settings saved in {file}. They apply from the next routing on.": "Einstellungen gespeichert in {file}. Sie gelten ab dem nächsten Routen.",
    "The board has changed in the meantime. The choice of the angles is not saved.": "Die Platine hat inzwischen gewechselt. Die Wahl der Winkel ist nicht gespeichert.",
    "Settings not available": "Einstellungen nicht verfügbar",
    "Routing incomplete": "Routen unvollständig",
    "Delete locked items?": "Gesperrte Elemente löschen?",
    "Delete": "Löschen",
    "Language: automatic": "Sprache: automatisch",
    (
        "Language of DiggerRouter. Automatic follows the language of KiCad, "
        "and the language of the system if KiCad follows it."
    ): (
        "Sprache von DiggerRouter. Automatisch folgt der Sprache von KiCad und der Sprache des "
        "Systems, wenn KiCad ihr folgt."
    ),
    "The window shows the new language when it is opened again.": (
        "Das Fenster zeigt die neue Sprache, sobald es wieder geöffnet wird."
    ),
}
