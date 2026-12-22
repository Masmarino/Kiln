var Etat;
(function (Etat) {
    Etat["Ouvert"] = "ouvert";
})(Etat || (Etat = {}));
class Refuge {
    chats;
    constructor(chats = []) {
        this.chats = chats;
    }
    ajoute(nom) {
        const chat = { nom, etat: Etat.Ouvert };
        this.chats.push(chat);
        return chat;
    }
}
const mina = new Refuge().ajoute('Mina');
console.log(mina.nom, mina.etat);
//# sourceMappingURL=essai.js.map