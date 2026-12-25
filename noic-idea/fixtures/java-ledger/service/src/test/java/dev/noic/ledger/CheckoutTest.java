package dev.noic.ledger;

import org.apache.ibatis.mapping.Environment;
import org.apache.ibatis.session.Configuration;
import org.apache.ibatis.session.SqlSessionFactoryBuilder;
import org.apache.ibatis.transaction.jdbc.JdbcTransactionFactory;
import org.h2.jdbcx.JdbcDataSource;
import org.junit.jupiter.api.Test;
import org.springframework.context.annotation.AnnotationConfigApplicationContext;
import static org.junit.jupiter.api.Assertions.*;

class CheckoutTest {
    @Test void springResolvesPricing() {
        try (var context = new AnnotationConfigApplicationContext(Checkout.class, PriceService.class)) {
            var bean = context.getBean(Checkout.class);
            assertEquals(375, bean.pay(new Product(7, "Coffee", 125), 3));
            assertThrows(ArithmeticException.class, () -> bean.pay(new Product(2, "Tea", 2), Integer.MAX_VALUE));
        }
    }

    @Test void loadsMapperByInterface() throws Exception {
        var source = new JdbcDataSource();
        source.setURL("jdbc:h2:mem:ledger");
        var configuration = new Configuration(new Environment("test", new JdbcTransactionFactory(), source));
        configuration.addMapper(Catalog.class);
        try (var session = new SqlSessionFactoryBuilder().build(configuration).openSession();
             var sql = session.getConnection().createStatement()) {
            sql.execute("CREATE TABLE products (id INT PRIMARY KEY, name VARCHAR(100))");
            sql.execute("INSERT INTO products VALUES (7, 'Coffee')");
            assertEquals("Coffee", session.getMapper(Catalog.class).name(7));
            assertNull(session.getMapper(Catalog.class).name(-1));
        }
    }
}
