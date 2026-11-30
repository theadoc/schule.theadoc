const questions = [
  [
    "Wie viele Symmetrieachsen hat ein Quadrat?",
    "4",
    "Zwei Achsen verbinden gegenüberliegende Seitenmitten, zwei sind Diagonalen."
  ],
  [
    "Wie viele hat ein Rechteck, das kein Quadrat ist?",
    "2",
    "Die beiden Achsen verlaufen durch gegenüberliegende Seitenmitten."
  ],
  [
    "Wie viele hat ein gleichseitiges Dreieck?",
    "3",
    "Jede Achse verbindet eine Ecke mit der Mitte der gegenüberliegenden Seite."
  ]
];
let step = thia.load()?.step ?? 0;

function showQuestion() {
  const finished = step >= questions.length;
  thia.set("question", { text: finished ? "Du hast alle Aufgaben gelöst." : questions[step][0] });
  thia.set("exercise", { hidden: finished });
  thia.set("answer", { value: "", disabled: false });
  thia.set("feedback", { text: "" });
  thia.set("next", { hidden: true });
}

thia.on("exercise", "submit", async () => {
  const { value } = await thia.read("answer");
  const [, expected, explanation] = questions[step];
  if (value.trim() !== expected) {
    thia.set("feedback", { text: "Versuch es noch einmal." });
    return;
  }
  thia.set("feedback", { text: "Richtig! " + explanation });
  thia.set("answer", { disabled: true });
  thia.set("next", { hidden: false });
});

thia.on("next", "click", () => {
  step += 1;
  thia.save({ step });
  showQuestion();
});

showQuestion();
