package dev.noic.ledger;

import org.springframework.context.annotation.AnnotationConfigApplicationContext;
import org.springframework.stereotype.Component;

@Component
public class Checkout {
    private final Pricing pricing;

    public Checkout(Pricing pricing) {
        this.pricing = pricing;
    }

    public int pay(Product product, int quantity) {
        return pricing.amount(product, quantity);
    }

    public static void main(String[] args) {
        try (var context = new AnnotationConfigApplicationContext(Checkout.class, PriceService.class)) {
            Checkout checkout = context.getBean(Checkout.class);
            Product coffee = new Product(7, "Coffee", 125);
            System.out.println("ledger=" + checkout.pay(coffee, 3));
        }
    }
}
