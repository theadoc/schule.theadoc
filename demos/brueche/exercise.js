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
const $ = id => document.getElementById(id);

function showQuestion() {
  const finished = step >= questions.length;
  $("question").textContent = finished ? "Du hast alle Aufgaben gelöst." : questions[step][0];
  $("exercise").hidden = finished;
  $("answer").value = "";
  $("answer").disabled = false;
  $("feedback").textContent = "";
  $("next").hidden = true;
}

$("exercise").addEventListener("submit", () => {
  const [, expected, explanation] = questions[step];
  if ($("answer").value.trim() !== expected) {
    $("feedback").textContent = "Versuch es noch einmal.";
    return;
  }
  $("feedback").textContent = "Richtig! " + explanation;
  $("answer").disabled = true;
  $("next").hidden = false;
});

$("next").addEventListener("click", () => {
  step += 1;
  thia.save({ step });
  showQuestion();
});

showQuestion();
