const SVG = "http://www.w3.org/2000/svg";
const UNIT = 40;
const COLS = 10;
const ROWS = 8;
const NAMES = ["A", "B", "C"];
// Each figure is mirrored at a vertical (x) or horizontal (y) axis on the grid.
const tasks = [
  { axis: { x: 5 }, points: [[1, 2], [4, 1], [3, 5]] },
  { axis: { x: 4 }, points: [[1, 1], [2, 6], [3, 3]] },
  { axis: { y: 4 }, points: [[2, 1], [8, 2], [5, 3]] },
];
const $ = id => document.getElementById(id);
const board = $("board");
let step = thia.load()?.step ?? 0;
let task;
let image = [];
let handles = [];

for (let x = 0; x <= COLS; x++) line($("grid"), x * UNIT, 0, x * UNIT, ROWS * UNIT);
for (let y = 0; y <= ROWS; y++) line($("grid"), 0, y * UNIT, COLS * UNIT, y * UNIT);

function line(parent, x1, y1, x2, y2) {
  const node = document.createElementNS(SVG, "line");
  for (const [key, value] of Object.entries({ x1, y1, x2, y2 })) node.setAttribute(key, value);
  parent.append(node);
  return node;
}

/** Coordinates across and along the axis, so both axis directions share one rule. */
function split([x, y]) {
  return task.axis.x !== undefined ? [x - task.axis.x, y] : [y - task.axis.y, x];
}

function mirror(point) {
  const [x, y] = point;
  return task.axis.x !== undefined ? [2 * task.axis.x - x, y] : [x, 2 * task.axis.y - y];
}

const pixels = points => points.map(([x, y]) => `${x * UNIT},${y * UNIT}`).join(" ");

function show() {
  const finished = step >= tasks.length;
  $("check").hidden = finished;
  $("next").hidden = true;
  $("feedback").textContent = "";
  if (finished) {
    $("task").textContent = "Du hast alle Figuren gespiegelt.";
    board.hidden = true;
    return;
  }
  task = tasks[step];
  $("task").textContent = `Figur ${step + 1} von ${tasks.length}: Spiegle das Dreieck ABC an der gestrichelten Achse.`;
  const { x, y } = task.axis;
  const axis = $("axis");
  if (x !== undefined) {
    Object.entries({ x1: x * UNIT, y1: 0, x2: x * UNIT, y2: ROWS * UNIT }).forEach(([k, v]) => axis.setAttribute(k, v));
  } else {
    Object.entries({ x1: 0, y1: y * UNIT, x2: COLS * UNIT, y2: y * UNIT }).forEach(([k, v]) => axis.setAttribute(k, v));
  }
  $("original").setAttribute("points", pixels(task.points));
  // Labels sit outside the triangle, away from its centre.
  const centre = [0, 1].map(axis => task.points.reduce((sum, point) => sum + point[axis], 0) / 3);
  $("labels").replaceChildren(...task.points.map(([px, py], i) => {
    const [dx, dy] = [px - centre[0], py - centre[1]];
    const length = Math.hypot(dx, dy) || 1;
    const text = document.createElementNS(SVG, "text");
    text.setAttribute("x", px * UNIT + (dx / length) * 20);
    text.setAttribute("y", py * UNIT + (dy / length) * 20);
    text.textContent = NAMES[i];
    return text;
  }));
  // The image starts on the axis, so no position gives the answer away.
  image = task.points.map((_, i) => (x !== undefined ? [x, 2 + 2 * i] : [3 + 2 * i, y]));
  handles = image.map((_, i) => handle(i));
  $("handles").replaceChildren(...handles);
  draw();
}

function handle(index) {
  const group = document.createElementNS(SVG, "g");
  group.setAttribute("class", "handle");
  group.setAttribute("tabindex", "0");
  group.setAttribute("role", "button");
  // A larger invisible circle makes the point easy to grab with a finger.
  const target = document.createElementNS(SVG, "circle");
  target.setAttribute("r", 26);
  target.setAttribute("class", "target");
  const circle = document.createElementNS(SVG, "circle");
  circle.setAttribute("r", 14);
  const text = document.createElementNS(SVG, "text");
  text.textContent = NAMES[index] + "′";
  group.append(target, circle, text);
  group.id = "punkt-" + NAMES[index].toLowerCase();

  group.addEventListener("pointerdown", event => {
    group.setPointerCapture(event.pointerId);
    group.classList.add("dragging");
  });
  group.addEventListener("pointermove", event => {
    if (!group.hasPointerCapture(event.pointerId)) return;
    const point = new DOMPoint(event.clientX, event.clientY).matrixTransform(board.getScreenCTM().inverse());
    move(index, [Math.round(point.x / UNIT), Math.round(point.y / UNIT)]);
  });
  group.addEventListener("pointerup", () => group.classList.remove("dragging"));
  group.addEventListener("keydown", event => {
    const delta = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
    if (!delta) return;
    event.preventDefault();
    move(index, [image[index][0] + delta[0], image[index][1] + delta[1]]);
  });
  return group;
}

function move(index, [x, y]) {
  const next = [Math.max(0, Math.min(COLS, x)), Math.max(0, Math.min(ROWS, y))];
  if (next[0] === image[index][0] && next[1] === image[index][1]) return;
  image[index] = next;
  handles[index].classList.remove("right", "wrong");
  $("feedback").textContent = "";
  draw();
}

function draw() {
  $("image").setAttribute("points", pixels(image));
  handles.forEach((node, i) => {
    const [x, y] = image[i];
    node.setAttribute("transform", `translate(${x * UNIT} ${y * UNIT})`);
    node.setAttribute("aria-label", `Punkt ${NAMES[i]}′ bei Spalte ${x}, Zeile ${y}`);
  });
}

/** Names the mistake for one point instead of only saying "wrong". */
function diagnose(index) {
  const name = NAMES[index];
  const [across, along] = split(task.points[index]);
  const [placedAcross, placedAlong] = split(image[index]);
  if (placedAcross === -across && placedAlong === along) return null;
  if (placedAlong !== along) {
    return `${name}′ liegt nicht gegenüber von ${name}: Punkt und Spiegelpunkt liegen auf einer Senkrechten zur Achse.`;
  }
  if (Math.sign(placedAcross) === Math.sign(across) || placedAcross === 0) {
    return `${name}′ muss auf der anderen Seite der Achse liegen.`;
  }
  return `${name} ist ${Math.abs(across)} Kästchen von der Achse entfernt, ${name}′ aber ${Math.abs(placedAcross)}. Der Abstand bleibt beim Spiegeln gleich.`;
}

$("check").addEventListener("click", () => {
  const offsets = image.map(([x, y], i) => [x - task.points[i][0], y - task.points[i][1]]);
  const shifted = offsets.every(([dx, dy]) => dx === offsets[0][0] && dy === offsets[0][1])
    && (offsets[0][0] !== 0 || offsets[0][1] !== 0);
  const problems = image.map((_, i) => diagnose(i));
  handles.forEach((node, i) => {
    node.classList.toggle("right", !problems[i]);
    node.classList.toggle("wrong", Boolean(problems[i]));
  });
  if (problems.every(problem => !problem)) {
    $("feedback").textContent = "Richtig gespiegelt! Jeder Punkt hat auf der anderen Seite denselben Abstand zur Achse.";
    $("check").hidden = true;
    $("next").hidden = false;
  } else if (shifted) {
    $("feedback").textContent = "Du hast das Dreieck verschoben. Beim Spiegeln klappt die Figur um: Was links weit außen liegt, liegt rechts auch weit außen.";
  } else {
    $("feedback").textContent = problems.filter(Boolean).join("\n");
  }
});

$("next").addEventListener("click", () => {
  step += 1;
  thia.save({ step });
  show();
});

show();
