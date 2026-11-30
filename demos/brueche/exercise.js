const questions = [
  [
    "1/2 __ 1/4",
    ">",
    "Bei gleichem Zähler ist der Bruch mit dem kleineren Nenner größer."
  ],
  [
    "2/6 __ 1/3",
    "=",
    "Kürze 2/6 mit 2. Du erhältst 1/3."
  ],
  [
    "3/8 __ 5/8",
    "<",
    "Bei gleichem Nenner entscheidet der Zähler."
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
